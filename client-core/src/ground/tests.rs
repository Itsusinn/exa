use super::*;
use exa_protocol::{
    frontier::ground::{INLINE_LIMIT, MAX_ITEMS, MAX_PAGES, MAX_REMOVED, PAGE_SIZE},
    ItemInstance, CROWBAR, FIELD_SUPPLIES,
};

mod frames;
mod pages;

const ME: Recipient = Recipient {
    connection: 7,
    player_id: i32::MAX as u32,
};
const OTHER: Recipient = Recipient { player_id: 1, ..ME };
const RECONNECT: Recipient = Recipient {
    connection: 8,
    ..ME
};
const TICK: u64 = 1 << 34;
const LARGE: usize = INLINE_LIMIT + 1;

// Build a real catalog through protocol exports only. VehiclePart is in model,
// which client-core deliberately does not depend on directly.
fn catalog() -> ItemRegistry {
    use exa_protocol::{
        inventory_block, EquipmentKind, ItemDefinition, ItemKind, UseEffect, AIR, BANDAGE, BERRIES,
        BLOCK_IDS, DRINK, ITEM_STACK_LIMIT, RATION, WATER,
    };
    let item = |id: &str, kind| ItemDefinition {
        id: id.into(),
        name: id.into(),
        kind,
        legacy_name: None,
        stack_limit: ITEM_STACK_LIMIT,
        mass_g: None,
        volume_ml: None,
        durability_max: None,
        effect: None,
    };
    let mut items = vec![
        item(FIELD_SUPPLIES, ItemKind::Supply),
        item(BANDAGE, ItemKind::Supply),
        ItemDefinition {
            stack_limit: 1,
            durability_max: Some(60),
            ..item(CROWBAR, ItemKind::Tool)
        },
    ];
    for (index, key) in BLOCK_IDS.into_iter().enumerate() {
        let block = index as u8;
        if !matches!(block, AIR | WATER) && inventory_block(block) == block {
            items.push(item(
                &key.replace("game:", "exa:"),
                ItemKind::Block(key.into()),
            ));
        }
    }
    for kind in EquipmentKind::ALL {
        items.push(item(kind.item_id(), ItemKind::Equipment(kind)));
    }
    for part in ["frame", "axle", "seat", "engine", "cargo_box"] {
        items.push(item(&format!("exa:vehicle/{part}"), ItemKind::Supply));
    }
    for id in [RATION, BERRIES, DRINK] {
        items.push(ItemDefinition {
            effect: Some(if id == DRINK {
                UseEffect::Water(1)
            } else {
                UseEffect::Food(1)
            }),
            ..item(id, ItemKind::Supply)
        });
    }
    ItemRegistry::try_from(items).unwrap()
}

fn rows(n: usize) -> Vec<GroundItem3d> {
    (0..n)
        .map(|i| GroundItem3d {
            id: u32::MAX - i as u32,
            position: [0.0, 22.5, -3.25],
            item_id: FIELD_SUPPLIES.into(),
            instance: None,
        })
        .collect()
}

fn tool(row: &mut GroundItem3d, uuid: [u8; 16]) {
    row.item_id = CROWBAR.into();
    row.instance = Some(ItemInstance {
        uuid,
        durability: 60,
    });
}

fn page(source: &[GroundItem3d], offset: usize) -> GroundPage {
    GroundPage::from_slice(ME.player_id, TICK, source, offset).unwrap()
}

fn paged(total: usize) -> GroundUpdate {
    GroundUpdate::Paged { total }
}

fn delta(base_tick: u64, before: usize, removed: &[u32]) -> GroundUpdate {
    GroundUpdate::Delta {
        base_tick,
        before,
        removed: removed.to_vec(),
    }
}

fn cache() -> GroundCache {
    GroundCache::new(ME).unwrap()
}

fn baseline(source: &[GroundItem3d], items: &ItemRegistry) -> GroundCache {
    let mut ground = cache();
    if source.len() > INLINE_LIMIT {
        for start in (0..source.len()).step_by(PAGE_SIZE) {
            ground.stage(ME, page(source, start), items).unwrap();
        }
        ground
            .prepare(ME, TICK, &paged(source.len()), vec![], items)
            .unwrap()
            .adopt();
    } else {
        ground
            .prepare(ME, TICK, &GroundUpdate::Inline, source.to_vec(), items)
            .unwrap()
            .adopt();
    }
    published(&ground, TICK, TICK, source);
    ground
}

fn published(ground: &GroundCache, tick: u64, changed: u64, source: &[GroundItem3d]) {
    assert_eq!(
        ground.state(),
        Some(GroundState {
            player_id: ME.player_id,
            tick,
            total: source.len()
        })
    );
    assert_eq!(ground.changed_at(), Some(changed));
    assert_eq!(ground.rows(), source);
}

fn hidden(ground: &GroundCache) {
    assert!(ground.rows().is_empty());
    assert_eq!(ground.state(), None);
    assert_eq!(ground.changed_at(), None);
}
