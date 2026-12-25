use super::*;
use exa_simulation::{equipment, EYE_HEIGHT};

mod operations;
mod pipes;
mod survival;

const HIDDEN: &str = "设备太远或被遮挡。";

// Fixtures supply existing equipment, held stacks and viewpoints. All
// transitions under test run through the player's actual command handlers.
fn seed(w: &mut VoxelWorld, kind: EquipmentKind, origin: [i32; 3]) {
    let id = w.industry.next_equipment_id();
    let mut d = crate::assembly::tests::device(id, kind, origin);
    d.utility = kind.initial_utility();
    assert!(d.valid());
    w.terrain.equipment.insert(id, d);
    *w.industry.next_equipment_id_for_test_mut() += 1;
}

fn hold(w: &mut VoxelWorld, item: &str, quantity: u32) {
    let mut bag = PlayerInventory::default();
    bag.slots[0] = Some(InventoryEntry {
        item_id: item.into(),
        quantity,
        instance: None,
    });
    w.players.get_mut(&1).unwrap().character.inventory = bag;
}

fn aim(w: &VoxelWorld, point: [f32; 3]) -> (f32, f32) {
    let [x, y, z] = w.players[&1].character.body.position;
    let dx = point[0] - x;
    let dz = point[2] - z;
    (
        dx.atan2(-dz),
        (point[1] - y - EYE_HEIGHT).atan2(dx.hypot(dz)),
    )
}

fn sight(w: &VoxelWorld, id: u64, point: [f32; 3]) -> (f32, f32) {
    let (yaw, pitch) = aim(w, point);
    let feet = w.players[&1].character.body.position;
    let hit = equipment::target(&w.terrain, feet, yaw, pitch).unwrap();
    assert_eq!(hit.equipment, Some(id));
    (yaw, pitch)
}

// Inspection and pipe commands also send receipts. Only the session
// feedback, request watermarks and command-specific rate limits may change.
fn no_commit(w: &mut VoxelWorld, action: impl FnOnce(&mut VoxelWorld)) {
    let p = &w.players[&1];
    let bag = p.character.inventory.clone();
    let activity = (
        p.actions.edit_after,
        p.pending_sounds(),
        p.character.recovery.fatigue(),
    );
    let devices = w.terrain.equipment.clone();
    let counters = (
        w.industry.revision(),
        w.industry.next_equipment_id(),
        w.survival_dirty,
        w.industry.interrupted_for_test(),
    );
    let ledger = w.industry.ledger();
    action(w);
    let p = &w.players[&1];
    assert_eq!(p.character.inventory, bag);
    assert_eq!(
        (
            p.actions.edit_after,
            p.pending_sounds(),
            p.character.recovery.fatigue()
        ),
        activity
    );
    assert_eq!(w.terrain.equipment, devices);
    assert_eq!(
        (
            w.industry.revision(),
            w.industry.next_equipment_id(),
            w.survival_dirty,
            w.industry.interrupted_for_test()
        ),
        counters
    );
    assert_eq!(w.industry.ledger(), ledger);
}

fn deny(w: &mut VoxelWorld, command: EquipmentCommand, reason: &str) {
    no_commit(w, |w| w.equipment_command(1, command));
    assert!(
        w.players[&1].actions.container_error == reason,
        "Wrong obstruction response"
    );
}

fn accept(w: &mut VoxelWorld, command: EquipmentCommand) {
    let before = w.industry.revision();
    w.equipment_command(1, command);
    let p = &w.players[&1];
    assert!(
        p.actions.container_error.is_empty(),
        "{}",
        p.actions.container_error
    );
    assert_eq!(w.industry.revision(), before + 1);
    assert_eq!(p.actions.edit_after, w.tick + 6);
}

// Its centre is in the neighbouring column. Even at 45 degrees the
// chassis ends before z=-3, clear of all devices and construction cells.
fn diagonal(w: &mut VoxelWorld) -> VehicleId {
    park(w, [0.25, 15., -1.7], FRAC_PI_4)
}

fn place_pump(yaw: f32, pitch: f32, inventory_revision: u64) -> EquipmentCommand {
    EquipmentCommand::Place {
        target: [-1, 14, -4],
        yaw,
        pitch,
        kind: EquipmentKind::Pump,
        axis: 0,
        tank_size: None,
        column_design: None,
        inventory_revision,
        slot: 0,
    }
}

#[test]
fn placement_needs_both_a_live_view_and_a_lost_surface_to_report_obstruction() {
    let (mut w, _rx) = world(GameMode::Survival);
    hold(&mut w, PUMP_ITEM, 1);
    diagonal(&mut w);
    let (yaw, pitch) = aim(&w, [-0.5, 15.7, -2.5]);
    assert!(equipment::target(&w.terrain, FEET, yaw, pitch).is_none());
    deny(&mut w, place_pump(yaw, pitch, 0), BLOCKED);
    let (yaw, pitch) = aim(&w, [-0.5, 15., -3.5]);
    assert_eq!(
        equipment::target(&w.terrain, FEET, yaw, pitch)
            .unwrap()
            .position,
        [-1, 14, -4]
    );
    let roster = w.frontier.roster.take().unwrap();
    deny(&mut w, place_pump(yaw, pitch, 0), BLOCKED);
    w.frontier.roster = Some(roster);
    deny(
        &mut w,
        place_pump(yaw, pitch, 0),
        "视线被车辆、驾驶员或居民挡住。",
    );
}

#[test]
fn building_and_removal_across_negative_seam_only_debit_on_visible_surface() {
    let (mut w, _rx) = world(GameMode::Sandbox);
    hold(&mut w, PUMP_ITEM, 2);
    let (yaw, pitch) = aim(&w, [-0.5, 15., -3.5]);
    let place = |inventory_revision| place_pump(yaw, pitch, inventory_revision);
    let frame = diagonal(&mut w);
    deny(&mut w, place(1), "物品栏已变化，请重试。");
    deny(&mut w, place(0), "视线被车辆、驾驶员或居民挡住。");
    assert!(w.terrain.equipment.is_empty());
    w.frontier.fleet.recover(frame, 1).unwrap();
    accept(&mut w, place(0));
    assert_eq!(w.terrain.equipment[&1].origin, [-1, 15, -4]);
    assert_eq!(w.terrain.equipment[&1].revision, 1);
    assert_eq!(
        w.players[&1].character.inventory.slots[0]
            .as_ref()
            .unwrap()
            .quantity,
        1
    );
    let (yaw, pitch) = sight(&w, 1, [-0.5, 15.5, -3.5]);
    let remove = EquipmentCommand::Remove {
        id: 1,
        revision: 1,
        yaw,
        pitch,
        inventory_revision: 1,
    };
    let frame = diagonal(&mut w);
    deny(&mut w, remove.clone(), "操作过快，请稍后重试。");
    w.tick += 6;
    deny(&mut w, remove.clone(), HIDDEN);
    w.frontier.fleet.recover(frame, 1).unwrap();
    // A rear frame touches the edge of the local query but lies beyond the hit.
    park(&mut w, [-0.5, 15., -6.1], 0.);
    accept(&mut w, remove);
    assert!(w.terrain.equipment.is_empty());
    assert_eq!(w.industry.next_equipment_id(), 2);
    let bag = &w.players[&1].character.inventory;
    assert_eq!(bag.revision, 2);
    assert_eq!(bag.slots[0].as_ref().unwrap().quantity, 2);
    deny(&mut w, place(0), "操作过快，请稍后重试。");
    w.tick += 6;
    deny(&mut w, place(0), "物品栏已变化，请重试。");
}

#[test]
fn pump_and_valve_require_clear_sight_but_ignore_ordinary_actors() {
    for kind in [EquipmentKind::Pump, EquipmentKind::Valve] {
        let (mut w, _rx) = world(GameMode::Sandbox);
        seed(&mut w, kind, [-1, 15, -4]);
        let frame = diagonal(&mut w);
        let (yaw, pitch) = sight(&w, 1, [-0.5, 15.5, -3.5]);
        let pump = kind == EquipmentKind::Pump;
        let command = EquipmentCommand::Configure {
            id: 1,
            revision: 0,
            yaw,
            pitch,
            enabled: true,
            opening: 0.4,
            pump_reversed: pump,
        };
        deny(&mut w, command.clone(), HIDDEN);
        w.frontier.fleet.recover(frame, 1).unwrap();
        let (tx, _peer) = mpsc::channel(64);
        w.register_at(2, tx, [-0.5, 15., -1.]).unwrap();
        w.npcs
            .spawn((Npc::zombie(1 << 31, [9; 16], [-0.5, 15., -2.]),));
        accept(&mut w, command.clone());
        let d = &w.terrain.equipment[&1];
        assert!(d.enabled);
        assert_eq!((d.opening, d.pump_reversed, d.revision), (0.4, pump, 1));
        w.tick += 6;
        deny(&mut w, command, "设备已变化，请重试。");
    }
}
