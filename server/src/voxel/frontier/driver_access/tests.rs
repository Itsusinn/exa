use crate::voxel::*;
use exa_model::vehicle::VehicleSlot;
use exa_simulation::{vehicle::VehiclePose, EYE_HEIGHT};
use fleet::{Change, VehicleId};

mod building;
mod devices;
mod pipes;
mod utility;

// Keep the reproduction independent of the production permission helper.
const DENIED: &str = "驾驶中无法进行此操作，请先下车。";
const CAR: [f32; 3] = [-0.5, 15., 0.15];
const WALK: [f32; 3] = [-0.5, 15., -1.45];
type Receiver = mpsc::Receiver<ServerMessage>;

fn login(w: &mut VoxelWorld, id: u32, position: [f32; 3]) -> Receiver {
    let (tx, mut rx) = mpsc::channel(256);
    w.register_profile(id, [id as u8; 16], format!("P{id}"), tx)
        .unwrap();
    let p = w.players.get_mut(&id).unwrap();
    p.body.position = position;
    p.body.grounded = true;
    p.inventory = PlayerInventory::default();
    while rx.try_recv().is_ok() {}
    rx
}

fn change(w: &mut VoxelWorld, car: VehicleId, action: Change) {
    let fleet = &mut w.frontier.fleet;
    let revision = fleet.get(car).unwrap().revision;
    fleet
        .replace(car, revision, action, &w.terrain, &[])
        .unwrap();
}

fn board(w: &mut VoxelWorld, car: VehicleId) {
    change(w, car, Change::Board(1));
    let vehicle = w.frontier.fleet.driven_by(1).unwrap();
    assert_eq!(vehicle.id, car);
    assert_eq!(vehicle.state.speed_mm_s(), 0);
    let p = w.players.get_mut(&1).unwrap();
    p.body.position = vehicle.state.pose.driver_feet();
    p.body.grounded = false;
}

fn leave(w: &mut VoxelWorld, car: VehicleId, position: [f32; 3]) {
    change(w, car, Change::Leave(1));
    assert!(w.frontier.fleet.driven_by(1).is_none());
    let p = w.players.get_mut(&1).unwrap();
    p.body.position = position;
    p.body.grounded = true;
}

fn world(position: [f32; 3], yaw: f32) -> (VoxelWorld, VehicleId, Receiver) {
    let mut map = Grid::unknown();
    for x in [-16, 0, 16, 32] {
        for z in [-16, 0, 16, 32] {
            for y in (0..WORLD_HEIGHT).step_by(16) {
                assert!(map.apply_chunk([x, y, z], &[AIR; 4096]));
            }
            for i in x..x + 16 {
                for k in z..z + 16 {
                    map.set([i, 14, k], GRAVEL);
                }
            }
        }
    }
    let mut w = VoxelWorld::with_map(12345, map).unwrap();
    w.mode = GameMode::Survival;
    w.npcs.clear();
    w.items.clear();
    let rx = login(&mut w, 1, [3., 15., 3.]);
    let pose = VehiclePose::new(position, yaw).unwrap();
    let car = w
        .frontier
        .fleet
        .create(pose, &w.terrain, &[w.players[&1].body.position])
        .unwrap();
    for slot in VehicleSlot::ALL {
        let v = w.frontier.fleet.get(car).unwrap();
        let mut assembly = v.assembly;
        assembly
            .install(v.service_context(), slot, slot.part())
            .unwrap();
        change(&mut w, car, Change::Service(assembly));
    }
    board(&mut w, car);
    w.take_survival_dirty();
    (w, car, rx)
}

fn hold(w: &mut VoxelWorld, item: &str, quantity: u32) {
    w.players.get_mut(&1).unwrap().inventory.slots[0] = Some(InventoryEntry {
        item_id: item.into(),
        quantity,
        instance: None,
    });
}

fn seed(w: &mut VoxelWorld, kind: EquipmentKind, origin: [i32; 3]) {
    let id = w.next_equipment_id;
    let mut d = crate::assembly::tests::device(id, kind, origin);
    d.utility = kind.initial_utility();
    assert!(d.valid());
    w.terrain.equipment.insert(id, d);
    w.next_equipment_id += 1;
}

fn aim(w: &VoxelWorld, point: [f32; 3]) -> (f32, f32) {
    let [x, y, z] = w.players[&1].body.position;
    let dx = point[0] - x;
    let dz = point[2] - z;
    (
        dx.atan2(-dz),
        (point[1] - y - EYE_HEIGHT).atan2(dx.hypot(dz)),
    )
}

fn sight(w: &VoxelWorld, id: u64, point: [f32; 3]) -> (f32, f32) {
    let (yaw, pitch) = aim(w, point);
    let hit = w.equipment_target(1, &w.players[&1], yaw, pitch).unwrap();
    assert_eq!(hit.equipment, Some(id));
    (yaw, pitch)
}

// Only private feedback, command receipts and the inspection timer may change.
fn unchanged(w: &mut VoxelWorld, action: impl FnOnce(&mut VoxelWorld)) {
    let terrain = w.terrain.clone();
    let bag = w.players[&1].inventory.clone();
    let chest = w.containers.clone();
    let retired = w.retired_chests.clone();
    let dirty = w.dirty_chunks.clone();
    let ledger = w.industry_ledger.clone();
    let state = |w: &VoxelWorld| {
        let p = &w.players[&1];
        (
            (
                p.open_container,
                p.edit_after,
                p.pending_sounds(),
                p.recovery,
                p.needs,
            ),
            (p.rest_view(), p.dressing.map(|d| d.view), p.craft_view()),
            (
                w.industry_revision,
                w.next_equipment_id,
                w.industry_interrupted,
                w.survival_dirty,
            ),
            w.players.get(&2).map(|p| {
                (
                    p.tx.capacity(),
                    p.container_error.clone(),
                    p.open_container,
                    p.inventory.clone(),
                    p.utility_reply.clone(),
                    p.pipe_reply.clone(),
                    p.unit_request.clone(),
                )
            }),
        )
    };
    let before = state(w);
    action(w);
    assert_eq!(state(w), before);
    assert_eq!(w.players[&1].inventory, bag);
    assert_eq!(w.containers, chest);
    assert_eq!(w.retired_chests, retired);
    assert_eq!(w.dirty_chunks, dirty);
    assert_eq!(w.industry_ledger, ledger);
    assert_eq!(w.terrain, terrain);
}

fn reject(w: &mut VoxelWorld, command: EquipmentCommand, expected: &str) {
    w.players.get_mut(&1).unwrap().container_error = "上一条反馈".into();
    unchanged(w, |w| w.equipment_command(1, command));
    assert!(
        w.players[&1].container_error == expected,
        "Wrong seated action rejection"
    );
}

fn commit(w: &mut VoxelWorld, command: EquipmentCommand) {
    let revision = w.industry_revision;
    w.equipment_command(1, command);
    assert_eq!(
        w.industry_revision,
        revision + 1,
        "{}",
        w.players[&1].container_error
    );
    assert_eq!(w.players[&1].edit_after, w.tick + 6);
}
