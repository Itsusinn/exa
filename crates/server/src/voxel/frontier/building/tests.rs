use super::*;
use crate::voxel::frontier::tests::{change, gravel_world, install};
use exa_simulation::{vehicle::VehiclePose, EYE_HEIGHT};
use fleet::{Change, VehicleId};
use std::fs;

mod devices;
mod residents;

const BUILD_SLOT: usize = 7;

fn world(mode: GameMode) -> VoxelWorld {
    let mut w = gravel_world(mode);
    let (tx, _rx) = mpsc::channel(128);
    w.register_profile(1, [7; 16], "Builder".into(), tx)
        .unwrap();
    w
}

fn park(w: &mut VoxelWorld, position: [f32; 3]) -> VehicleId {
    let pose = VehiclePose::new(position, 0.).unwrap();
    w.frontier
        .fleet
        .create(pose, &w.terrain, &[w.players[&1].character.body.position])
        .unwrap()
}

fn aim(w: &VoxelWorld, point: [f32; 3]) -> (f32, f32) {
    let [x, y, z] = w.players[&1].character.body.position;
    let dx = point[0] - x;
    let dz = point[2] - z;
    (
        dx.atan2(-dz).rem_euclid(std::f32::consts::TAU),
        (point[1] - y - EYE_HEIGHT).atan2(dx.hypot(dz)),
    )
}

// Fixtures supply the item, but every debit goes through the command.
fn hold(w: &mut VoxelWorld, item: &str, quantity: u32) {
    let bag = &mut w.players.get_mut(&1).unwrap().character.inventory;
    let slot = BUILD_SLOT;
    assert!(bag.slots[slot]
        .as_ref()
        .is_none_or(|i| i.instance.is_none()));
    bag.selected = slot as u8;
    bag.slots[slot] = Some(InventoryEntry {
        instance: None,
        item_id: item.into(),
        quantity,
    });
}

fn edit(w: &VoxelWorld, target: [i32; 3], face: [i32; 3], place: bool) -> BlockEdit {
    let (yaw, pitch) = aim(
        w,
        std::array::from_fn(|i| target[i] as f32 + 0.5 + face[i] as f32 * 0.5),
    );
    let bag = &w.players[&1].character.inventory;
    BlockEdit {
        target,
        expected: w.terrain.get(target),
        yaw,
        pitch,
        place,
        slot: bag.selected,
        inventory_revision: bag.revision,
    }
}

fn device(w: &VoxelWorld, target: [i32; 3], kind: EquipmentKind, axis: u8) -> EquipmentCommand {
    place_device(edit(w, target, [0, 1, 0], true), kind, axis)
}

fn place_device(c: BlockEdit, kind: EquipmentKind, axis: u8) -> EquipmentCommand {
    EquipmentCommand::Place {
        target: c.target,
        yaw: c.yaw,
        pitch: c.pitch,
        slot: c.slot,
        inventory_revision: c.inventory_revision,
        kind,
        axis,
        tank_size: None,
        column_design: None,
    }
}

fn rejected(w: &mut VoxelWorld, reason: &str, command: impl FnOnce(&mut VoxelWorld)) {
    let terrain = w.terrain.clone();
    let containers = w.containers.clone();
    let retired = w.retired_chests.clone();
    let frontier = w.frontier_snapshot().unwrap();
    let industry = (
        w.industry.next_equipment_id(),
        w.industry.revision(),
        w.industry.ledger(),
    );
    let dirty = (
        w.dirty_chunks.clone(),
        w.survival_dirty,
        w.industry.interrupted_for_test(),
    );
    let p = &w.players[&1];
    let inventory = p.character.inventory.clone();
    let activity = (
        p.actions.edit_after,
        p.pending_sounds(),
        p.character.recovery.fatigue(),
    );
    command(w);
    let p = &w.players[&1];
    assert!(
        p.actions.container_error.contains(reason),
        "{:?}",
        p.actions.container_error
    );
    assert_eq!(p.character.inventory, inventory);
    assert_eq!(
        (
            p.actions.edit_after,
            p.pending_sounds(),
            p.character.recovery.fatigue()
        ),
        activity
    );
    assert_eq!(w.terrain, terrain);
    assert_eq!(w.containers, containers);
    assert_eq!(w.retired_chests, retired);
    assert_eq!(w.frontier_snapshot().unwrap(), frontier);
    assert_eq!(
        (
            w.industry.next_equipment_id(),
            w.industry.revision(),
            &w.industry.ledger()
        ),
        (industry.0, industry.1, &industry.2)
    );
    assert_eq!(
        (
            &w.dirty_chunks,
            w.survival_dirty,
            w.industry.interrupted_for_test()
        ),
        (&dirty.0, dirty.1, dirty.2)
    );
}

fn reopen(mut w: VoxelWorld) {
    let dir = crate::test_dir("r7-c2c3a-validation/worlds");
    let path = dir.path().join("world.bin");
    w.unregister_player(1);
    let before = w.frontier_snapshot().unwrap();
    w.save(&path).unwrap();
    assert!(fs::read(&path)
        .unwrap()
        .starts_with(b"DNG3D001\xdc\x00\x10\x1d"));
    let loaded = VoxelWorld::load(&path).unwrap();
    assert_eq!(loaded.frontier_snapshot().unwrap(), before);
    assert_eq!(loaded.terrain, w.terrain);
    assert_eq!(loaded.containers, w.containers);
    assert_eq!(
        loaded.industry.next_equipment_id(),
        w.industry.next_equipment_id()
    );
    assert_eq!(loaded.industry.revision(), w.industry.revision());
    assert_eq!(loaded.industry.ledger(), w.industry.ledger());
    assert_eq!(loaded.saved_players, w.saved_players);
}

#[test]
fn low_side_and_adjacent_tread_across_negative_seams() {
    let mut w = world(GameMode::Sandbox);
    for x in -2..=0 {
        w.terrain.set([x, 15, -2], PLANK);
        w.terrain.set([x, 15, -1], ROAD_LANDING);
    }
    park(&mut w, [-0.5, 16., -0.5]);
    w.players.get_mut(&1).unwrap().character.body.position = [-0.5, 15., 2.5];
    // The low support voxel is two indices below the body, across Y=16.
    rejected(&mut w, "车辆", |w| {
        w.edit_block(1, edit(w, [-1, 14, 0], [0, 1, 0], false))
    });
    // Removing the middle tread would leave a one-metre vertical riser.
    rejected(&mut w, "车辆", |w| {
        let mut c = edit(w, [-1, 15, -1], [0, 1, 0], false);
        (c.yaw, c.pitch) = aim(w, [-0.5, 15.5, -0.5]);
        w.edit_block(1, c);
    });
    // A new half tread under the low end preserves the pose and all joins.
    let item = w.registry.block_item_id(ROAD_LANDING).unwrap();
    hold(&mut w, item, 1);
    w.edit_block(1, edit(&w, [-1, 14, 0], [0, 1, 0], true));
    assert_eq!(w.terrain.get([-1, 15, 0]), ROAD_LANDING);
    w.tick += 6;
    w.edit_block(1, edit(&w, [-1, 14, 1], [0, 1, 0], false));
    assert_eq!(w.terrain.get([-1, 14, 1]), AIR);
    reopen(w);
}

#[test]
fn frame_rejects_furniture_and_container_but_only_driver_needs_extra_height() {
    let mut w = world(GameMode::Sandbox);
    let id = park(&mut w, [10.5, 15., 10.5]);
    w.players.get_mut(&1).unwrap().character.body.position = [10.5, 15., 13.5];
    let cell = [10, 15, 10];
    w.retired_chests.insert(cell, 8);
    for block in [
        CHEST,
        FurnitureKind::Toolbox.block(FurnitureFacing::PosZ),
        ROAD_STEP,
    ] {
        let item = w.registry.block_item_id(block).unwrap();
        hold(&mut w, item, 1);
        rejected(&mut w, "车辆", |w| {
            w.edit_block(1, edit(w, [10, 14, 10], [0, 1, 0], true))
        });
    }
    // Test an actual Fleet seat reservation without simulating driving.
    install(&mut w, id);
    change(&mut w, id, Change::Board(10));
    w.terrain.set([10, 17, 9], STONE);
    hold(&mut w, TANK_ITEM, 1);
    let support = edit(&w, [10, 17, 9], [0, 0, 1], true);
    let tank = place_device(support, EquipmentKind::Tank, 0);
    rejected(&mut w, "驾驶员", |w| w.equipment_command(1, tank));
    let item = w.registry.block_item_id(CHEST).unwrap();
    hold(&mut w, item, 1);
    let ceiling = edit(&w, [10, 17, 9], [0, 0, 1], true);
    rejected(&mut w, "车辆", |w| w.edit_block(1, ceiling.clone()));
    assert_eq!(w.frontier.fleet.get(id).unwrap().driver, Some(10));
    change(&mut w, id, Change::Leave(10));
    w.edit_block(1, ceiling);
    assert_eq!(w.terrain.get([10, 17, 10]), CHEST);
    assert_eq!(w.containers[&[10, 17, 10]].revision, 1);
    reopen(w);
}
