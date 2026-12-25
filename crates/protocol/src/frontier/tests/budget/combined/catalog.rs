//! Test registry like frontier/frame/tests. Keep the three exercised definitions
//! aligned with crates/catalog/items/supplies.json. Other rows satisfy catalog
//! coverage only. No server dependency or JSON loader in exa-protocol.

use crate::{
    inventory_block, EquipmentKind, ItemDefinition, ItemKind, ItemRegistry, UseEffect, AIR,
    BANDAGE, BERRIES, BLOCK_IDS, CROWBAR, DRINK, FIELD_SUPPLIES, ITEM_STACK_LIMIT, RATION, WATER,
};
use exa_model::vehicle::VehiclePart;

pub(super) fn catalog() -> ItemRegistry {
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
        ItemDefinition {
            name: "Field supplies".into(),
            legacy_name: Some("Field supplies".into()),
            mass_g: Some(750),
            volume_ml: Some(1000),
            ..item(FIELD_SUPPLIES, ItemKind::Supply)
        },
        ItemDefinition {
            name: "绷带".into(),
            mass_g: Some(30),
            volume_ml: Some(80),
            ..item(BANDAGE, ItemKind::Supply)
        },
        ItemDefinition {
            name: "撬棍".into(),
            stack_limit: 1,
            mass_g: Some(1250),
            volume_ml: Some(500),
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
    for part in VehiclePart::ALL {
        items.push(item(part.item_id(), ItemKind::Supply));
    }
    for (id, effect) in [
        (RATION, UseEffect::Food(4500)),
        (BERRIES, UseEffect::Food(1500)),
        (DRINK, UseEffect::Water(5000)),
    ] {
        items.push(ItemDefinition {
            effect: Some(effect),
            ..item(id, ItemKind::Supply)
        });
    }
    ItemRegistry::try_from(items).unwrap()
}
