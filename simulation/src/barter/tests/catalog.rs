use exa_model::{
    block::{AIR, BLOCK_IDS, WATER},
    furniture::inventory_block,
    item::{
        ItemDefinition, ItemKind, ItemRegistry, UseEffect, BANDAGE, BERRIES, CROWBAR, DRINK,
        FIELD_SUPPLIES, ITEM_STACK_LIMIT, RATION,
    },
    vehicle::VehiclePart,
    EquipmentKind,
};
use std::sync::LazyLock;

// Use the model's live catalogs and the stack, effect and durability values of
// the traded supplies and crowbar. Keep the server and JSON loader out of simulation.
pub(super) static ITEMS: LazyLock<ItemRegistry> = LazyLock::new(|| {
    let row = |id: &str, kind| ItemDefinition {
        id: id.into(),
        name: id.into(),
        legacy_name: None,
        kind,
        stack_limit: ITEM_STACK_LIMIT,
        mass_g: None,
        volume_ml: None,
        durability_max: None,
        effect: None,
    };
    let mut rows = vec![
        row(FIELD_SUPPLIES, ItemKind::Supply),
        row(BANDAGE, ItemKind::Supply),
        row("exa:craft/scrap", ItemKind::Supply),
        ItemDefinition {
            stack_limit: 1,
            durability_max: Some(60),
            ..row(CROWBAR, ItemKind::Tool)
        },
    ];
    for (id, effect) in [
        (RATION, UseEffect::Food(4500)),
        (BERRIES, UseEffect::Food(1500)),
        (DRINK, UseEffect::Water(5000)),
    ] {
        rows.push(ItemDefinition {
            effect: Some(effect),
            ..row(id, ItemKind::Supply)
        });
    }
    for (index, key) in BLOCK_IDS.into_iter().enumerate() {
        let block = index as u8;
        if !matches!(block, AIR | WATER) && inventory_block(block) == block {
            rows.push(row(
                &key.replace("game:", "exa:"),
                ItemKind::Block(key.into()),
            ));
        }
    }
    for kind in EquipmentKind::ALL {
        rows.push(row(kind.item_id(), ItemKind::Equipment(kind)));
    }
    for part in VehiclePart::ALL {
        rows.push(row(part.item_id(), ItemKind::Supply));
    }
    ItemRegistry::try_from(rows).unwrap()
});
