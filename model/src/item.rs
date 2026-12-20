//! Stable item identities. A label may change without changing placement or storage.
use crate::{block::*, furniture::inventory_block, vehicle::VehiclePart, EquipmentKind};
use serde::{Deserialize, Serialize, Serializer};
use std::collections::BTreeMap;

mod instance;
pub use instance::{ItemInstance, CROWBAR, ITEM_STACK_LIMIT};

pub const FIELD_SUPPLIES: &str = "exa:field_supplies";
pub const RATION: &str = "exa:ration";
pub const DRINK: &str = "exa:drinking_water";
pub const BANDAGE: &str = "exa:bandage";
pub const BERRIES: &str = "exa:berries";

#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum UseEffect {
    Food(u16),
    Water(u16),
}

pub const LEGACY_PREFIX: &str = "legacy:";
pub const MAX_ITEM_KEY: usize = 128 + LEGACY_PREFIX.len();

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum ItemKind {
    Block(String),
    Equipment(EquipmentKind),
    Supply,
    Tool,
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct ItemDefinition {
    pub id: String,
    pub name: String,
    /// Immutable pre-v17 save key. New definitions need no legacy key.
    pub legacy_name: Option<String>,
    pub kind: ItemKind,
    pub stack_limit: u32,
    pub mass_g: Option<u32>,
    pub volume_ml: Option<u32>,
    pub durability_max: Option<u32>,
    pub effect: Option<UseEffect>,
}

fn valid_id(id: &str) -> bool {
    // v17–24 already allowed arbitrary unknown exa:foo keys. A slash was
    // illegal there, so no previously inert item can become a placeable one.
    if matches!(
        id,
        "exa:road/step"
            | "exa:road/landing"
            | "exa:craft/cloth"
            | "exa:craft/scrap"
            | "exa:craft/stone_knife"
            | "exa:craft/stone_hammer"
    ) {
        return true;
    }
    if id.starts_with("exa:vehicle/") {
        return VehiclePart::from_item(id).is_some();
    }
    if id.starts_with("exa:utility/") {
        return EquipmentKind::from_item(id).is_some_and(EquipmentKind::is_utility);
    }
    if let Some(name) = id.strip_prefix("exa:furniture/") {
        return crate::furniture::FurnitureKind::ALL.iter().any(|kind| {
            let base = kind.block(crate::furniture::FurnitureFacing::PosZ);
            BLOCK_IDS[base as usize].strip_prefix("game:furniture/") == Some(name)
        });
    }
    id.len() <= 64
        && id.strip_prefix("exa:").is_some_and(|key| {
            !key.is_empty()
                && key
                    .bytes()
                    .all(|c| c.is_ascii_lowercase() || c.is_ascii_digit() || c == b'_')
        })
}

/// Serialize definitions only. Both the asset loader and the network receiver
/// validate the complete table before exposing any of its indexes.
#[derive(Clone, Debug, PartialEq, Eq, Deserialize)]
#[serde(try_from = "Vec<ItemDefinition>")]
pub struct ItemRegistry {
    definitions: BTreeMap<String, ItemDefinition>,
    legacy: BTreeMap<String, String>,
    blocks: Box<[Option<String>; BLOCK_IDS.len()]>,
}

impl Serialize for ItemRegistry {
    fn serialize<S: Serializer>(&self, serializer: S) -> Result<S::Ok, S::Error> {
        serializer.collect_seq(self.definitions.values())
    }
}

impl TryFrom<Vec<ItemDefinition>> for ItemRegistry {
    type Error = String;

    fn try_from(rows: Vec<ItemDefinition>) -> Result<Self, String> {
        if rows.len() > 1024 {
            return Err("too many item definitions".into());
        }
        let mut definitions = BTreeMap::new();
        let mut legacy = BTreeMap::new();
        let mut blocks = [const { None }; BLOCK_IDS.len()];
        for row in rows {
            let id = &row.id;
            if !valid_id(id)
                || row.name.trim().is_empty()
                || row.name.len() > 128
                || row.name.chars().any(char::is_control)
                || !(1..=ITEM_STACK_LIMIT).contains(&row.stack_limit)
                || row.effect.is_some_and(|effect| {
                    let (UseEffect::Food(n) | UseEffect::Water(n)) = effect;
                    row.kind != ItemKind::Supply
                        || row.legacy_name.is_some()
                        || !(1..=10000).contains(&n)
                })
                || row.mass_g == Some(0)
                || row.volume_ml == Some(0)
                || row.durability_max.is_some_and(|max| {
                    max == 0 || row.stack_limit != 1 || row.kind != ItemKind::Tool
                })
            {
                return Err(format!("invalid item definition {id}"));
            }
            if definitions.contains_key(id) {
                return Err(format!("duplicate item id {id}"));
            }
            if let Some(old) = &row.legacy_name {
                if old.trim().is_empty()
                    || old.len() > 128
                    || legacy.insert(old.clone(), id.clone()).is_some()
                {
                    return Err(format!("invalid or duplicate legacy name for {id}"));
                }
            }
            match &row.kind {
                ItemKind::Block(key) => {
                    let index = BLOCK_IDS
                        .iter()
                        .position(|&k| k == key)
                        .ok_or_else(|| format!("unknown block {key}"))?;
                    if index != inventory_block(index as u8) as usize
                        || index == AIR as usize
                        || index == WATER as usize
                        || key.strip_prefix("game:") != id.strip_prefix("exa:")
                        || blocks[index].replace(id.clone()).is_some()
                    {
                        return Err(format!("invalid block binding {id}"));
                    }
                }
                ItemKind::Equipment(kind)
                    if kind.item_id() != id
                        || (kind.is_utility()
                            && (row.legacy_name.is_some()
                                || row.stack_limit != ITEM_STACK_LIMIT)) =>
                {
                    return Err(format!("invalid equipment binding {id}"))
                }
                _ => {}
            }
            definitions.insert(id.clone(), row);
        }
        for (index, key) in BLOCK_IDS.iter().enumerate() {
            if index == inventory_block(index as u8) as usize
                && index != AIR as usize
                && index != WATER as usize
                && blocks[index].is_none()
            {
                return Err(format!("missing block item {key}"));
            }
        }
        for part in VehiclePart::ALL {
            let id = part.item_id();
            if !definitions.get(id).is_some_and(|d| {
                d.kind == ItemKind::Supply
                    && d.stack_limit == ITEM_STACK_LIMIT
                    && d.legacy_name.is_none()
                    && d.effect.is_none()
                    && d.durability_max.is_none()
            }) {
                return Err(format!("missing or invalid vehicle part {id}"));
            }
        }
        for kind in EquipmentKind::ALL {
            if !definitions
                .get(kind.item_id())
                .is_some_and(|d| d.kind == ItemKind::Equipment(kind))
            {
                return Err(format!("missing equipment item {kind:?}"));
            }
        }
        if !definitions
            .get(FIELD_SUPPLIES)
            .is_some_and(|d| d.kind == ItemKind::Supply)
        {
            return Err("missing field supplies".into());
        }
        if !definitions
            .get(CROWBAR)
            .is_some_and(|d| d.durability_max.is_some())
        {
            return Err("missing durable crowbar".into());
        }
        if !definitions
            .get(BANDAGE)
            .is_some_and(|d| d.kind == ItemKind::Supply && d.stack_limit >= 2 && d.effect.is_none())
        {
            return Err("missing or invalid bandage".into());
        }
        for id in [RATION, DRINK, BERRIES] {
            if !definitions.get(id).is_some_and(|d| {
                d.stack_limit >= 2
                    && matches!(
                        (id, d.effect),
                        (DRINK, Some(UseEffect::Water(_)))
                            | (RATION | BERRIES, Some(UseEffect::Food(_)))
                    )
            }) {
                return Err(format!("missing or invalid consumable {id}"));
            }
        }
        Ok(Self {
            definitions,
            legacy,
            blocks: Box::new(blocks),
        })
    }
}

impl ItemRegistry {
    pub fn get(&self, id: &str) -> Option<&ItemDefinition> {
        self.definitions.get(id)
    }
    pub fn iter(&self) -> impl ExactSizeIterator<Item = &ItemDefinition> {
        self.definitions.values()
    }

    pub fn display_name<'a>(&'a self, id: &'a str) -> &'a str {
        self.get(id).map_or_else(
            || id.strip_prefix(LEGACY_PREFIX).unwrap_or(id),
            |d| d.name.as_str(),
        )
    }

    pub fn stack_limit(&self, id: &str) -> u32 {
        self.get(id).map_or(ITEM_STACK_LIMIT, |d| d.stack_limit)
    }

    pub fn block_item_id(&self, block: u8) -> Option<&str> {
        self.blocks.get(inventory_block(block) as usize)?.as_deref()
    }

    pub fn item_block(&self, id: &str) -> Option<u8> {
        self.blocks
            .iter()
            .position(|key| key.as_deref() == Some(id))
            .map(|i| i as u8)
    }

    pub fn migrate_name(&self, name: &str) -> String {
        // Even a legacy item literally called "exa:pipe" must stay inert.
        self.legacy
            .get(name)
            .cloned()
            .unwrap_or_else(|| format!("{LEGACY_PREFIX}{name}"))
    }

    pub fn valid_saved_id(id: &str) -> bool {
        valid_id(id)
            || id
                .strip_prefix(LEGACY_PREFIX)
                .is_some_and(|s| !s.is_empty() && s.len() <= 128)
    }
}
