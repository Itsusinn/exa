//! Embedded to keep the standalone server and exported game self-contained.
use anyhow::{Context, Result};
use exa_model::item::{ItemDefinition, ItemRegistry};
use std::sync::LazyLock;

fn load() -> Result<ItemRegistry> {
    let mut definitions = Vec::new();
    for (file, data) in [
        ("blocks.json", include_str!("../assets/items/blocks.json")),
        (
            "equipment.json",
            include_str!("../assets/items/equipment.json"),
        ),
        (
            "supplies.json",
            include_str!("../assets/items/supplies.json"),
        ),
    ] {
        definitions.extend(
            serde_json::from_str::<Vec<ItemDefinition>>(data)
                .with_context(|| format!("parse item definitions in {file}"))?,
        );
    }
    ItemRegistry::try_from(definitions).map_err(anyhow::Error::msg)
}

pub fn registry() -> Result<&'static ItemRegistry> {
    static REGISTRY: LazyLock<Result<ItemRegistry>> = LazyLock::new(load);
    REGISTRY
        .as_ref()
        .map_err(|e| anyhow::anyhow!("item registry: {e:#}"))
}

#[cfg(test)]
mod tests {
    use super::*;
    use exa_protocol::*;

    #[test]
    fn every_legacy_key_has_a_stable_binding() {
        let table = registry().unwrap();
        // Freeze the world v16 names independently of future label edits.
        for (old, id) in [
            ("草方块", "exa:grass"),
            ("泥土", "exa:dirt"),
            ("石块", "exa:stone"),
            ("原木", "exa:wood"),
            ("树叶", "exa:leaves"),
            ("木板", "exa:plank"),
            ("箱子", "exa:chest"),
            ("沙子", "exa:sand"),
            ("砂岩", "exa:sandstone"),
            ("砾石", "exa:gravel"),
            ("黏土", "exa:clay"),
            ("雪块", "exa:snow"),
            ("冰块", "exa:ice"),
            ("苔石", "exa:moss_stone"),
            ("玄武岩", "exa:basalt"),
            ("白桦原木", "exa:birch_wood"),
            ("白桦树叶", "exa:birch_leaves"),
            ("松木", "exa:pine_wood"),
            ("松针叶", "exa:pine_leaves"),
            ("煤矿石", "exa:coal_ore"),
            ("铁矿石", "exa:iron_ore"),
            ("铜矿石", "exa:copper_ore"),
            ("蒸馏塔", "exa:column"),
            ("回流蒸馏塔", "exa:reflux_column"),
            ("冷凝器", "exa:condenser"),
            ("再沸器", "exa:reboiler"),
            ("回流三通", "exa:tee"),
            ("储罐", "exa:tank"),
            ("管道", "exa:pipe"),
            ("测试泵", "exa:pump"),
            ("阀门", "exa:valve"),
            ("密闭罐", "exa:vessel"),
            ("双流换热器", "exa:heat_exchanger"),
            ("管架", "exa:pipe_rack"),
            ("Field supplies", "exa:field_supplies"),
            ("Supplies", "exa:supplies"),
        ] {
            assert_eq!(table.migrate_name(old), id);
        }
        for block in GRASS..BLOCK_IDS.len() as u8 {
            if block != WATER {
                let id = table.block_item_id(block).unwrap();
                assert_eq!(table.item_block(id), Some(block));
            }
        }
        assert_eq!(table.block_item_id(AIR), None);
        assert_eq!(table.block_item_id(WATER), None);
        assert_eq!(table.item_block(FIELD_SUPPLIES), None);
        assert_eq!(table.item_block("石块"), None);
        assert_eq!(EquipmentKind::from_item("管道"), None);
        for kind in EquipmentKind::ALL {
            assert_eq!(
                table.get(kind.item_id()).unwrap().kind,
                ItemKind::Equipment(kind)
            );
        }
    }

    #[test]
    fn renamed_labels_and_reordering_do_not_change_identity_or_wire_mapping() {
        let mut defs: Vec<_> = registry().unwrap().iter().cloned().collect();
        defs.reverse();
        for d in &mut defs {
            d.name = "Same label".into();
        }
        let table = ItemRegistry::try_from(defs).unwrap();
        assert_eq!(table.migrate_name("石块"), "exa:stone");
        assert_eq!(table.item_block("exa:stone"), Some(STONE));
        assert_eq!(table.display_name(PIPE_ITEM), "Same label");
        let message = ServerMessage::ItemCatalog(table);
        let bytes = rmp_serde::to_vec(&message).unwrap();
        assert!(bytes.len() < 1_048_576);
        assert_eq!(
            rmp_serde::from_slice::<ServerMessage>(&bytes).unwrap(),
            message
        );
    }

    #[test]
    fn bad_definitions_are_rejected_in_assets_and_on_the_wire() {
        let source: Vec<_> = registry().unwrap().iter().cloned().collect();
        let reject = |rows: Vec<ItemDefinition>| {
            let bytes = rmp_serde::to_vec(&rows).unwrap();
            assert!(ItemRegistry::try_from(rows).is_err());
            assert!(rmp_serde::from_slice::<ItemRegistry>(&bytes).is_err());
        };
        let mut dup = source.clone();
        dup.push(source[0].clone());
        reject(dup);
        let mut bad = source.clone();
        bad[0].legacy_name = source[1].legacy_name.clone();
        reject(bad);
        let mut missing = source.clone();
        missing.retain(|d| d.id != PIPE_ITEM);
        reject(missing);
        for key in ["game:water", "game:air", "game:unknown"] {
            let mut bad = source.clone();
            bad[0].kind = ItemKind::Block(key.into());
            reject(bad);
        }
        let mut bad = source.clone();
        bad[0].kind = ItemKind::Equipment(EquipmentKind::Pipe);
        reject(bad);
        for limit in [0, 65] {
            let mut bad = source.clone();
            bad[0].stack_limit = limit;
            reject(bad);
        }
        let mut rows = source;
        let mut tool = rows[0].clone();
        tool.id = "exa:sample_tool".into();
        tool.legacy_name = None;
        tool.kind = ItemKind::Tool;
        tool.durability_max = Some(100);
        rows.push(tool);
        reject(rows.clone());
        rows.last_mut().unwrap().stack_limit = 1;
        assert!(ItemRegistry::try_from(rows.clone()).is_ok());
        rows.last_mut().unwrap().durability_max = Some(0);
        reject(rows);
    }
}
