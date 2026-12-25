//! Embedded to keep the standalone server and exported game self-contained.
use anyhow::{Context, Result};
use exa_model::item::{ItemDefinition, ItemInstance, ItemRegistry};
use std::sync::LazyLock;
use uuid::Uuid;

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
        (
            "crafting.json",
            include_str!("../assets/items/crafting.json"),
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

// v18 keeps the immutable rkyv layouts. The reserved prefix cannot occur in a
// v17 definition ID, and arbitrary v1–16 names are migrated before decoding.
pub(crate) fn archive_key(id: &str, instance: Option<ItemInstance>) -> String {
    match instance {
        Some(i) => format!(
            "instance:{}:{}:{id}",
            Uuid::from_bytes(i.uuid).simple(),
            i.durability
        ),
        None => id.to_owned(),
    }
}

pub(crate) fn split_key(key: &str) -> Result<(&str, Option<ItemInstance>)> {
    let Some(rest) = key.strip_prefix("instance:") else {
        return Ok((key, None));
    };
    let (uuid, rest) = rest.split_once(':').context("missing instance UUID")?;
    let (wear, id) = rest
        .split_once(':')
        .context("missing instance durability")?;
    let instance = ItemInstance {
        uuid: *Uuid::parse_str(uuid)?.as_bytes(),
        durability: wear.parse()?,
    };
    anyhow::ensure!(
        archive_key(id, Some(instance)) == key,
        "noncanonical item instance"
    );
    Ok((id, Some(instance)))
}

#[derive(Default)]
pub(crate) struct InstanceCheck(std::collections::HashSet<[u8; 16]>);

impl InstanceCheck {
    /// Reserve checked, previously unregistered tools only if the transfer commits.
    pub(crate) fn register_pending_then<T>(
        &mut self,
        pending: Self,
        commit: impl FnOnce() -> Result<T, &'static str>,
    ) -> Result<T, &'static str> {
        if pending.0.iter().any(|id| self.0.contains(id)) {
            return Err("工具身份冲突，无法操作。");
        }
        let value = commit()?;
        self.0.extend(pending.0);
        Ok(value)
    }

    /// Merge only a fully restored fleet. A conflict even in the last cargo
    /// slot must leave the existing ownership index unchanged.
    pub(crate) fn register_fleet(&mut self, fleet: &crate::voxel::fleet::Fleet) -> Result<()> {
        let mut pending = Self::default();
        for item in fleet.all().flat_map(|v| v.cargo.iter().flatten()) {
            pending.check(&item.item_id, item.quantity, item.instance)?;
        }
        anyhow::ensure!(
            self.0.is_disjoint(&pending.0),
            "vehicle tool already owned outside fleet"
        );
        self.0.extend(pending.0);
        Ok(())
    }

    pub(crate) fn contains(&self, id: &[u8; 16]) -> bool {
        self.0.contains(id)
    }

    pub(crate) fn check(
        &mut self,
        id: &str,
        count: u32,
        instance: Option<ItemInstance>,
    ) -> Result<()> {
        let max = registry()?.get(id).and_then(|d| d.durability_max);
        match (instance, max) {
            (None, None) => Ok(()),
            (Some(i), Some(max))
                if count == 1
                    && (1..=max).contains(&i.durability)
                    && i.uuid != [0; 16]
                    && self.0.insert(i.uuid) =>
            {
                Ok(())
            }
            _ => anyhow::bail!("missing, invalid or duplicate item instance for {id}"),
        }
    }

    /// Allocate only after all fallible request checks, then commit the batch immediately.
    pub(crate) fn allocate_tool_uuids(&mut self, count: usize) -> Result<Vec<[u8; 16]>> {
        self.allocate_tool_uuids_then(count, |batch| Ok(batch.to_vec()))
            .map_err(anyhow::Error::msg)
    }

    /// Register the batch only after the domain transition succeeds.
    pub(crate) fn allocate_tool_uuids_then<T>(
        &mut self,
        count: usize,
        commit: impl FnOnce(&[[u8; 16]]) -> Result<T, &'static str>,
    ) -> Result<T, &'static str> {
        self.allocate_tool_uuids_using(count, || *Uuid::new_v4().as_bytes(), commit)
    }

    fn allocate_tool_uuids_using<T>(
        &mut self,
        count: usize,
        mut candidate: impl FnMut() -> [u8; 16],
        commit: impl FnOnce(&[[u8; 16]]) -> Result<T, &'static str>,
    ) -> Result<T, &'static str> {
        if count > exa_protocol::INVENTORY_SLOTS {
            return Err("新工具数量超过背包容量。");
        }
        if count == 0 {
            return commit(&[]);
        }

        let attempts = count * 4;
        let mut batch = Vec::with_capacity(count);
        let mut pending = std::collections::HashSet::with_capacity(count);
        for _ in 0..attempts {
            if batch.len() == count {
                break;
            }
            let uuid = candidate();
            if uuid != [0; 16] && !self.0.contains(&uuid) && pending.insert(uuid) {
                batch.push(uuid);
            }
        }
        if batch.len() != count {
            return Err("无法分配唯一的工具编号。");
        }
        let value = commit(&batch)?;
        self.0.extend(batch.iter().copied());
        Ok(value)
    }

    #[cfg(test)]
    pub(crate) fn allocate_tool_uuids_with(
        &mut self,
        count: usize,
        candidate: impl FnMut() -> [u8; 16],
    ) -> Result<Vec<[u8; 16]>> {
        self.allocate_tool_uuids_using(count, candidate, |batch| Ok(batch.to_vec()))
            .map_err(anyhow::Error::msg)
    }

    #[cfg(test)]
    pub(crate) fn registered_count(&self) -> usize {
        self.0.len()
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use exa_model::vehicle::VehiclePart;
    use exa_protocol::*;

    #[test]
    fn durable_keys_are_canonical_bounded_and_unique() {
        let mut check = InstanceCheck::default();
        let tool = ItemInstance {
            uuid: [7; 16],
            durability: 32,
        };
        let key = archive_key(CROWBAR, Some(tool));
        assert_eq!(split_key(&key).unwrap(), (CROWBAR, Some(tool)));
        for malformed in [
            "instance:",
            "instance:bad:3:exa:crowbar",
            &key.replace(":32:", ":032:"),
        ] {
            assert!(split_key(malformed).is_err());
        }
        assert!(check.check(CROWBAR, 1, None).is_err());
        assert!(check.check(CROWBAR, 2, Some(tool)).is_err());
        assert!(check.check(FIELD_SUPPLIES, 1, Some(tool)).is_err());
        for durability in [0, 61] {
            assert!(check
                .check(CROWBAR, 1, Some(ItemInstance { durability, ..tool }))
                .is_err());
        }
        check.check(CROWBAR, 1, Some(tool)).unwrap();
        assert!(check
            .check(
                CROWBAR,
                1,
                Some(ItemInstance {
                    durability: 5,
                    ..tool
                })
            )
            .is_err());
    }

    #[test]
    fn tool_uuid_batches_are_bounded_atomic_and_unique() {
        let old = [0x44; 16];
        let mut check = InstanceCheck::default();
        check
            .check(
                CROWBAR,
                1,
                Some(ItemInstance {
                    uuid: old,
                    durability: 1,
                }),
            )
            .unwrap();

        let mut candidates = [old, [0; 16], [0x55; 16], [0x55; 16], [0x66; 16]].into_iter();
        let batch = check
            .allocate_tool_uuids_with(2, || candidates.next().unwrap())
            .unwrap();
        assert_eq!(batch, vec![[0x55; 16], [0x66; 16]]);
        assert!(check.contains(&old));
        assert!(batch.iter().all(|id| check.contains(id)));
        let mut next = [[0x55; 16], [0x88; 16]].into_iter();
        assert_eq!(
            check
                .allocate_tool_uuids_with(1, || next.next().unwrap())
                .unwrap(),
            vec![[0x88; 16]]
        );

        let before = check.0.clone();
        let mut attempts = 0;
        let mut repeated = || {
            attempts += 1;
            [0x77; 16]
        };
        assert!(check.allocate_tool_uuids_with(2, &mut repeated).is_err());
        assert_eq!(attempts, 8);
        assert_eq!(check.0, before);
        assert!(check
            .allocate_tool_uuids_with(0, || panic!("empty batch drew candidate"))
            .unwrap()
            .is_empty());
        assert!(check
            .allocate_tool_uuids(exa_protocol::INVENTORY_SLOTS + 1)
            .is_err());
        assert_eq!(check.0, before);
    }

    #[test]
    fn carried_load_counts_each_stack_once_and_flags_unknown_legacy_items() {
        let table = registry().unwrap();
        assert!(table
            .iter()
            .all(|d| d.mass_g.is_some() && d.volume_ml.is_some()));
        let mut bag = PlayerInventory::default();
        for (slot, item_id, quantity) in [
            (0, "exa:stone", 3),
            (35, "exa:stone", 2),
            (9, "legacy:Box", 4),
        ] {
            bag.slots[slot] = Some(InventoryEntry {
                item_id: item_id.into(),
                quantity,
                instance: None,
            });
        }
        assert_eq!(
            bag.load(table),
            CarryLoad {
                mass_g: 13000,
                volume_ml: 5000,
                unmeasured: 4
            }
        );
    }

    #[test]
    fn utility_catalog_is_complete_bounded_and_never_promotes_legacy_names() {
        let table = registry().unwrap();
        assert!(
            table.display_name(PUMP_ITEM) == "泵",
            "Wrong pump display name"
        );
        assert!(
            table.migrate_name("测试泵") == PUMP_ITEM,
            "Wrong test pump mapping"
        );
        assert!(
            table.migrate_name("泵") == "legacy:泵",
            "Wrong legacy pump key"
        );
        assert_eq!(table.iter().len(), 63);
        for (kind, id, name) in [
            (
                EquipmentKind::Generator,
                "exa:utility/generator",
                "燃料发电机",
            ),
            (EquipmentKind::Cable, "exa:utility/cable", "电缆"),
            (EquipmentKind::WaterIntake, "exa:utility/intake", "取水机"),
            (
                EquipmentKind::WaterPurifier,
                "exa:utility/purifier",
                "净水器",
            ),
        ] {
            assert_eq!(EquipmentKind::from_item(id), Some(kind));
            let row = table.get(id).unwrap();
            assert!(row.name == name, "Wrong utility label for {id}");
            assert_eq!(row.stack_limit, 64);
            assert!(row.mass_g.is_some() && row.volume_ml.is_some() && row.legacy_name.is_none());
            for old in [id, name] {
                assert!(
                    table.migrate_name(old) == format!("legacy:{old}"),
                    "Wrong legacy utility mapping for {id}"
                );
                assert!(table.get(&table.migrate_name(old)).is_none());
            }
        }
        assert!(!ItemRegistry::valid_saved_id("exa:utility/battery"));
        assert!(!ItemRegistry::valid_saved_id("exa:utility/cable/"));
        let catalog = ServerMessage::ItemCatalog(table.clone());
        let bytes = rmp_serde::to_vec(&catalog).unwrap();
        println!("ItemCatalog message bytes={}", bytes.len());
        assert!(bytes.len() < 1_048_576);
        assert!(exa_codec::frame::encode(&bytes).is_some());
        assert!(
            rmp_serde::from_slice::<ServerMessage>(&bytes).unwrap() == catalog,
            "Catalog round trip changed item definitions"
        );
        let old: Vec<_> = table
            .iter()
            .filter(|row| !row.id.starts_with("exa:utility/"))
            .cloned()
            .collect();
        assert!(rmp_serde::from_slice::<ItemRegistry>(&rmp_serde::to_vec(&old).unwrap()).is_err());
    }

    #[test]
    fn vehicle_parts_are_ordinary_stacks_with_no_legacy_or_instance_binding() {
        let table = registry().unwrap();
        let mut check = InstanceCheck::default();
        for (part, name) in
            VehiclePart::ALL
                .into_iter()
                .zip(["车架", "轮轴", "驾驶座", "动力机", "货箱"])
        {
            let id = part.item_id();
            let row = table.get(id).unwrap();
            assert!(row.name == name, "Wrong vehicle part label for {id}");
            assert_eq!(row.kind, ItemKind::Supply);
            assert_eq!(row.stack_limit, 64);
            assert!(row.mass_g.is_some() && row.volume_ml.is_some());
            assert!(row.effect.is_none() && row.durability_max.is_none());
            assert!(row.legacy_name.is_none());
            assert!(ItemRegistry::valid_saved_id(id));
            assert_eq!(table.item_block(id), None);
            assert_eq!(EquipmentKind::from_item(id), None);
            for old in [name, id] {
                let migrated = table.migrate_name(old);
                assert!(
                    migrated == format!("legacy:{old}"),
                    "Wrong legacy vehicle part mapping for {id}"
                );
                assert!(table.get(&migrated).is_none());
                assert_eq!(VehiclePart::from_item(&migrated), None);
            }
            assert_eq!(split_key(&archive_key(id, None)).unwrap(), (id, None));
            check.check(id, 64, None).unwrap();
            let instance = ItemInstance {
                uuid: [3; 16],
                durability: 1,
            };
            assert!(check.check(id, 1, Some(instance)).is_err());
        }
        assert_eq!(check.registered_count(), 0);
        for bad in [
            "exa:vehicle/",
            "exa:vehicle/axle/",
            "exa:vehicle/front_axle",
            "exa:vehicle/Frame",
        ] {
            assert!(!ItemRegistry::valid_saved_id(bad));
            assert!(table.get(bad).is_none());
        }
        assert!(ItemRegistry::valid_saved_id("exa:vehicle_frame"));
        assert!(table.get("exa:vehicle_frame").is_none());
    }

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
            assert!(
                table.migrate_name(old) == id,
                "Legacy alias did not resolve to {id}"
            );
        }
        for block in GRASS..BLOCK_IDS.len() as u8 {
            if block != WATER {
                let id = table.block_item_id(block).unwrap();
                assert_eq!(table.item_block(id), Some(inventory_block(block)));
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
        assert!(
            table.migrate_name("石块") == "exa:stone",
            "Renaming changed the stone alias"
        );
        assert_eq!(table.item_block("exa:stone"), Some(STONE));
        assert_eq!(table.display_name(PIPE_ITEM), "Same label");
        let message = ServerMessage::ItemCatalog(table);
        let bytes = rmp_serde::to_vec(&message).unwrap();
        assert!(bytes.len() < 1_048_576);
        assert!(
            rmp_serde::from_slice::<ServerMessage>(&bytes).unwrap() == message,
            "Reordered catalog did not round trip"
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
        for part in VehiclePart::ALL {
            let i = source
                .iter()
                .position(|row| row.id == part.item_id())
                .unwrap();
            let mut missing = source.clone();
            missing.remove(i);
            reject(missing);
            let corruptions: [fn(&mut ItemDefinition); 8] = [
                |d| d.legacy_name = Some("old part".into()),
                |d| d.effect = Some(UseEffect::Food(1)),
                |d| d.effect = Some(UseEffect::Water(1)),
                |d| d.kind = ItemKind::Equipment(EquipmentKind::Pipe),
                |d| d.kind = ItemKind::Block("game:stone".into()),
                |d| d.kind = ItemKind::Tool,
                |d| d.stack_limit = 1,
                |d| {
                    d.kind = ItemKind::Tool;
                    d.stack_limit = 1;
                    d.durability_max = Some(10);
                },
            ];
            for corrupt in corruptions {
                let mut bad = source.clone();
                corrupt(&mut bad[i]);
                reject(bad);
            }
        }
        let mut bad = source.clone();
        bad.iter_mut()
            .find(|row| row.id == FIELD_SUPPLIES)
            .unwrap()
            .legacy_name = Some("Supplies".into());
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
        for effect in [
            None,
            Some(UseEffect::Water(0)),
            Some(UseEffect::Water(10001)),
            Some(UseEffect::Food(50)),
        ] {
            let mut bad = source.clone();
            bad.iter_mut().find(|d| d.id == DRINK).unwrap().effect = effect;
            reject(bad);
        }
        let mut rows = source;
        let mut tool = rows
            .iter()
            .find(|d| d.id == FIELD_SUPPLIES)
            .unwrap()
            .clone();
        tool.id = "exa:sample_tool".into();
        tool.legacy_name = None;
        tool.effect = None;
        tool.kind = ItemKind::Tool;
        tool.durability_max = Some(100);
        rows.push(tool);
        reject(rows.clone());
        rows.last_mut().unwrap().stack_limit = 1;
        assert!(ItemRegistry::try_from(rows.clone()).is_ok());
        rows.last_mut().unwrap().durability_max = Some(0);
        reject(rows);
    }

    #[test]
    fn failed_domain_commit_does_not_register_candidate_tool_uuids() {
        let mut check = InstanceCheck::default();
        let candidate = [91; 16];
        let result = check.allocate_tool_uuids_using(
            1,
            || candidate,
            |_| Err::<(), _>("candidate settlement rejected"),
        );
        assert!(result.is_err());
        assert!(!check.contains(&candidate));
        assert_eq!(
            check.allocate_tool_uuids_then(0, |batch| {
                assert!(batch.is_empty());
                Ok(42)
            }),
            Ok(42)
        );
    }
}
