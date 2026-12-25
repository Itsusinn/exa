//! A roll follows one weighted path, yielding at most one stack or one tool.
//! Resolve and bound every path at catalog load, including unused tables.
use super::*;
use std::collections::BTreeSet;

const MAX_DEPTH: u32 = 8;

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct Table {
    id: String,
    entries: Vec<Entry>,
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields, tag = "kind", rename_all = "snake_case")]
enum Entry {
    Empty {
        weight: u32,
    },
    Table {
        weight: u32,
        id: String,
    },
    Item {
        weight: u32,
        id: String,
        quantity: [u32; 2],
        durability: Option<[u32; 2]>,
    },
}

impl Entry {
    fn weight(&self) -> u32 {
        match self {
            Self::Empty { weight } | Self::Table { weight, .. } | Self::Item { weight, .. } => {
                *weight
            }
        }
    }
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
pub(super) struct Anchor {
    pub id: String,
    pub at: [i32; 3],
    #[serde(default = "chest", deserialize_with = "storage_block")]
    pub block: u8,
    table: String,
    rolls: u32,
}

#[derive(Default)]
pub(super) struct Loot {
    tables: BTreeMap<String, Vec<Entry>>,
    // Longest path and largest possible stack per draw.
    bounds: BTreeMap<String, (u32, u32)>,
}

pub(super) fn valid_key(key: &str) -> bool {
    (1..=64).contains(&key.len())
        && key
            .bytes()
            .all(|b| b.is_ascii_lowercase() || b.is_ascii_digit() || matches!(b, b'_' | b'-'))
}

fn chest() -> u8 {
    CHEST
}

fn storage_block<'de, D: serde::Deserializer<'de>>(input: D) -> std::result::Result<u8, D::Error> {
    let name = String::deserialize(input)?;
    BLOCK_IDS
        .iter()
        .position(|&key| key == name)
        .map(|i| i as u8)
        .filter(|&id| container_block(id))
        .ok_or_else(|| serde::de::Error::custom(format!("not a storage block: {name}")))
}

impl Loot {
    pub(super) fn parse(json: &str) -> Result<Self> {
        let tables: Vec<Table> = serde_json::from_str(json).context("loot tables JSON")?;
        ensure!(
            (1..=128).contains(&tables.len()),
            "invalid loot table count"
        );
        let mut loot = Self::default();
        for Table { id, entries } in tables {
            ensure!(
                valid_key(&id) && (1..=64).contains(&entries.len()),
                "invalid loot table {id}"
            );
            ensure!(
                loot.tables.insert(id, entries).is_none(),
                "duplicate loot table"
            );
        }
        for id in loot.tables.keys() {
            validate(id, &loot.tables, &mut loot.bounds, &mut BTreeSet::new())?;
        }
        Ok(loot)
    }

    pub(super) fn check(&self, anchor: &Anchor) -> Result<()> {
        let &(_, max) = self
            .bounds
            .get(&anchor.table)
            .context("missing anchor loot table")?;
        ensure!(
            valid_key(&anchor.id)
                && (1..=CONTAINER_SLOTS as u32).contains(&anchor.rolls)
                && max * anchor.rolls <= CONTAINER_STACK_LIMIT,
            "invalid or oversized loot anchor {}",
            anchor.id
        );
        Ok(())
    }

    pub(super) fn roll(&self, anchor: &Anchor, position: [i32; 3], seed: u64) -> ContainerSnapshot {
        let mut items: Vec<InventoryEntry> = Vec::new();
        for draw in 0..anchor.rolls {
            let mut table = &anchor.table;
            let entropy = hash(seed, draw as i32, 0, 0);
            for depth in 1..=MAX_DEPTH {
                let entries = &self.tables[table];
                let total: u32 = entries.iter().map(Entry::weight).sum();
                let mut ticket = (hash(entropy, depth as i32, 1, 0) % u64::from(total)) as u32;
                let selected = entries
                    .iter()
                    .find(|e| {
                        if ticket < e.weight() {
                            return true;
                        }
                        ticket -= e.weight();
                        false
                    })
                    .expect("validated positive loot weights");
                match selected {
                    Entry::Empty { .. } => break,
                    Entry::Table { id, .. } => table = id,
                    Entry::Item {
                        id,
                        quantity,
                        durability,
                        ..
                    } => {
                        let sample = |[lo, hi]: [u32; 2], domain| {
                            lo + (hash(entropy, 0, domain, 0) % u64::from(hi - lo + 1)) as u32
                        };
                        let instance = durability.map(|range| ItemInstance {
                            uuid: tool_id(entropy, position, draw),
                            durability: sample(range, 3),
                        });
                        let stack = InventoryEntry {
                            item_id: id.clone(),
                            quantity: sample(*quantity, 2),
                            instance,
                        };
                        if let Some(existing) = items.iter_mut().find(|s| s.stacks_with(&stack)) {
                            existing.quantity += stack.quantity;
                        } else {
                            items.push(stack);
                        }
                        break;
                    }
                }
            }
        }
        ContainerSnapshot {
            position,
            revision: 0,
            items,
        }
    }
}

fn validate<'a>(
    id: &'a str,
    tables: &'a BTreeMap<String, Vec<Entry>>,
    bounds: &mut BTreeMap<String, (u32, u32)>,
    path: &mut BTreeSet<&'a str>,
) -> Result<(u32, u32)> {
    if let Some(&known) = bounds.get(id) {
        return Ok(known);
    }
    ensure!(
        path.len() < MAX_DEPTH as usize && path.insert(id),
        "cyclic or deep loot table {id}"
    );
    let registry = crate::items::registry()?;
    let mut depth = 1;
    let mut max = 0;
    for entry in tables
        .get(id)
        .with_context(|| format!("unknown loot table {id}"))?
    {
        ensure!(
            (1..=10000).contains(&entry.weight()),
            "invalid weight in {id}"
        );
        match entry {
            Entry::Empty { .. } => (),
            Entry::Table { id, .. } => {
                let (child_depth, count) = validate(id, tables, bounds, path)?;
                depth = depth.max(child_depth + 1);
                ensure!(depth <= MAX_DEPTH, "deep loot table {id}");
                max = max.max(count);
            }
            Entry::Item {
                id,
                quantity: [lo, hi],
                durability,
                ..
            } => {
                let definition = registry
                    .get(id)
                    .with_context(|| format!("unknown loot item {id}"))?;
                ensure!(
                    *lo > 0 && lo <= hi && *hi <= definition.stack_limit.min(CONTAINER_STACK_LIMIT),
                    "invalid loot quantity for {id}"
                );
                match (definition.durability_max, durability) {
                    (None, None) => (),
                    (Some(limit), Some([a, b])) if *hi == 1 && *a > 0 && a <= b && *b <= limit => {}
                    _ => anyhow::bail!("invalid loot durability for {id}"),
                }
                max = max.max(*hi);
            }
        }
    }
    path.remove(id);
    bounds.insert(id.to_owned(), (depth, max));
    Ok((depth, max))
}

// Explicit byte order and delimited keys keep draws independent of iteration order
// and the standard library's randomized map hash.
pub(super) fn keyed(seed: u64, keys: [&str; 3]) -> u64 {
    keys.into_iter().fold(seed, |h, key| {
        key.bytes()
            .chain([0])
            .fold(h, |h, b| hash(h, i32::from(b), 17, 0))
    })
}

// UUIDv8: reserve the final six bytes for the exact position and draw. These
// fields are injective within a world even if two entropy hashes coincide.
fn tool_id(entropy: u64, [x, y, z]: [i32; 3], draw: u32) -> [u8; 16] {
    const { assert!(WORLD_LIMIT <= 32768 && WORLD_HEIGHT <= 256 && CONTAINER_SLOTS <= 256) };
    let mut bytes = [0; 16];
    bytes[..8].copy_from_slice(&entropy.to_be_bytes());
    bytes[6] = bytes[6] & 0x0f | 0x80;
    bytes[8] = 0x80;
    bytes[9] = (entropy >> 8) as u8;
    bytes[10..12].copy_from_slice(&(x as i16).to_be_bytes());
    bytes[12..14].copy_from_slice(&(z as i16).to_be_bytes());
    bytes[14] = y as u8;
    bytes[15] = draw as u8;
    bytes
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn rejects_unbounded_or_invalid_tables_even_if_unused() {
        for bad in [
            LOOT.replace("\"weight\":6", "\"weight\":0"),
            LOOT.replace("\"weight\":6", "\"weight\":10001"),
            LOOT.replace("exa:ration","exa:unknown"),
            LOOT.replace("[1,3]","[3,2]"),
            LOOT.replace("[1,3]","[1,65]"),
            LOOT.replace("[1,3]","[0,1]"),
            LOOT.replace("[1,1]","[1,2]"),
            LOOT.replace("[12,48]","[12,61]"),
            LOOT.replace("[12,48]","[0,48]"),
            LOOT.replace(",\"durability\":[12,48]",""),
            LOOT.replace("exa:crowbar","exa:ration"),
            LOOT.replace("provisions","pantry"),
            LOOT.replacen("provisions","missing",1),
            LOOT.replacen("provisions","pantry",1),
            LOOT.replace("\"kind\":\"empty\"","\"kind\":\"empty\",\"quantity\":[1,3]"),
            r#"[{"id":"a","entries":[{"kind":"table","weight":1,"id":"b"}]},{"id":"b","entries":[{"kind":"table","weight":1,"id":"a"}]}]"#.into(),
        ] {
            assert!(Loot::parse(&bad).is_err(),"{bad}");
        }
        let mut tables =
            vec![serde_json::json!({"id":"t0","entries":[{"kind":"empty","weight":1}]})];
        for i in 1..=MAX_DEPTH {
            tables.push(serde_json::json!({"id":format!("t{i}"),"entries":[{"kind":"table","weight":1,"id":format!("t{}",i-1)}]}));
            assert_eq!(
                Loot::parse(&serde_json::to_string(&tables).unwrap()).is_ok(),
                i < MAX_DEPTH
            );
        }
    }

    #[test]
    fn draws_merge_only_ordinary_items_and_preserve_independent_tools() {
        let anchor = Anchor {
            id: "shelf".into(),
            at: [0, 1, 0],
            block: CHEST,
            table: "root".into(),
            rolls: 24,
        };
        let roll = |json: &str| {
            let table = Loot::parse(json).unwrap();
            table.check(&anchor).unwrap();
            table.roll(&anchor, [-32768, 127, 32767], 77).items
        };
        assert!(roll(r#"[{"id":"root","entries":[{"kind":"empty","weight":1}]}]"#).is_empty());
        let ordinary = r#"[{"id":"root","entries":[{"kind":"item","weight":1,"id":"exa:ration","quantity":[3,3]}]}]"#;
        let items = roll(ordinary);
        assert_eq!(items.len(), 1);
        assert_eq!(items[0].quantity, 72);
        assert!(Loot::parse(&ordinary.replace("[3,3]", "[1,64]"))
            .unwrap()
            .check(&anchor)
            .is_err());
        let tools = r#"[{"id":"root","entries":[{"kind":"table","weight":1,"id":"nested"}]},{"id":"nested","entries":[{"kind":"item","weight":1,"id":"exa:crowbar","quantity":[1,1],"durability":[6,8]}]}]"#;
        let items = roll(tools);
        assert_eq!(items, roll(tools));
        assert_eq!(items.len(), 24);
        let mut check = crate::items::InstanceCheck::default();
        for item in items {
            check
                .check(&item.item_id, item.quantity, item.instance)
                .unwrap();
            assert!((6..=8).contains(&item.instance.unwrap().durability));
        }
    }
}
