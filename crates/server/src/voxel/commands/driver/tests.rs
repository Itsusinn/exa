//! Staged setup only: supply parts and stock, commit Board through Fleet,
//! and place the body at the seat. No vehicle command or world tick is assumed.
use crate::voxel::*;
use exa_model::vehicle::VehicleSlot;
use exa_protocol::frontier::PublicScene;
use exa_simulation::vehicle::{drive, VehiclePose};
use fleet::{Change, VehicleId};

mod actions;
mod travel;

type Peer = mpsc::Receiver<ServerMessage>;
const PARK: [f32; 3] = [35.5, 7., 31.5];

fn login(w: &mut VoxelWorld, id: u32) -> Peer {
    let (tx, rx) = mpsc::channel(128);
    w.register_profile(id, [id as u8; 16], format!("Player{id}"), tx)
        .unwrap();
    rx
}

fn world() -> (VoxelWorld, Peer) {
    let mut w = VoxelWorld::fixture(12345);
    w.mode = GameMode::Survival;
    w.npcs.clear();
    let peer = login(&mut w, 1);
    let p = w.players.get_mut(&1).unwrap();
    p.character.body.grounded = true;
    p.character.inventory.slots[9] = Some(InventoryEntry {
        item_id: "exa:wood".into(),
        quantity: 1,
        instance: None,
    });
    w.survival_dirty = false;
    (w, peer)
}

fn change(w: &mut VoxelWorld, id: VehicleId, change: Change) {
    let row = w.frontier.fleet.get(id).unwrap();
    let near = w
        .vehicle_neighbors(row.state.pose.position(), 1, Some(id))
        .unwrap();
    w.frontier
        .fleet
        .replace(id, row.revision, change, &w.terrain, &near.actors)
        .unwrap();
}

fn board(w: &mut VoxelWorld, moving: bool) {
    let pose = VehiclePose::new(PARK, 0.).unwrap();
    let actors: Vec<_> = w
        .players
        .values()
        .map(|p| p.character.body.position)
        .collect();
    let id = w.frontier.fleet.create(pose, &w.terrain, &actors).unwrap();
    let row = w.frontier.fleet.get(id).unwrap();
    let mut assembly = row.assembly;
    for slot in VehicleSlot::ALL {
        assembly
            .install(row.service_context(), slot, slot.part())
            .unwrap();
    }
    change(w, id, Change::Service(assembly));
    change(w, id, Change::Board(1));
    w.players.get_mut(&1).unwrap().character.body.position = pose.driver_feet();
    if moving {
        let row = w.frontier.fleet.driven_by(1).unwrap();
        let near = w.vehicle_neighbors(PARK, 1, Some(id)).unwrap();
        let step = drive::step(
            &near.view(&w.terrain),
            row.state,
            row.assembly,
            PlayerInput {
                forward: 1.,
                ..Default::default()
            },
        )
        .unwrap();
        assert_eq!(step.spent_millijoules, 0);
        change(w, id, Change::Drive { driver: 1, step });
    }
    let state = w.frontier.fleet.driven_by(1).unwrap().state;
    assert_eq!(state.speed_mm_s() != 0, moving);
    w.players.get_mut(&1).unwrap().character.body = Body {
        position: state.pose.driver_feet(),
        velocity: state
            .pose
            .forward()
            .map(|v| v * state.speed_mm_s() as f32 / 1000.),
        grounded: !moving,
    };
}

fn leave(w: &mut VoxelWorld) {
    let row = w.frontier.fleet.driven_by(1).unwrap();
    let pose = row.state.pose;
    let near = w
        .vehicle_neighbors(pose.position(), 1, Some(row.id))
        .unwrap();
    let feet = near.view(&w.terrain).exit(pose).unwrap();
    let id = row.id;
    change(w, id, Change::Leave(1));
    assert!(w.frontier.fleet.driven_by(1).is_none());
    assert_eq!(w.frontier.fleet.get(id).unwrap().driver, None);
    w.players.get_mut(&1).unwrap().character.body = Body {
        position: feet,
        grounded: true,
        ..Default::default()
    };
}

// Recreate the player prefix from this same frame without moving the body.
fn scene(w: &VoxelWorld) -> Result<PublicScene> {
    let mut players: Vec<_> = w
        .players
        .iter()
        .map(|(&id, p)| Actor3d {
            id,
            kind: 0,
            position: p.character.body.position,
            yaw: p.character.yaw,
            hp: p.character.hp,
            max_hp: 100,
        })
        .collect();
    players.sort_by_key(|p| p.id);
    w.public_scene(
        1,
        &w.npcs
            .actors(w.players[&1].character.body.position, &players),
    )
}

// Compare all action state except the separate feedback/watermark fields.
fn unchanged(w: &mut VoxelWorld, send: impl FnOnce(&mut VoxelWorld)) {
    let p = &w.players[&1];
    let body = p.character.body;
    let bag = p.character.inventory.clone();
    let before = (
        p.character.hp,
        p.character.needs,
        p.character.injuries,
        p.character.recovery,
        p.character.thermal,
    );
    let view = w.needs_view(p);
    let craft = w.craft_view(1).unwrap();
    let patches = w.survival.patches.clone();
    let dirty = (w.survival_dirty, w.dirty_chunks.clone());
    let vehicle = w.frontier_snapshot().unwrap();
    let frame = scene(w).unwrap();
    send(w);
    let p = &w.players[&1];
    assert_eq!(p.character.body, body);
    assert_eq!(p.character.inventory, bag);
    assert_eq!(
        (
            p.character.hp,
            p.character.needs,
            p.character.injuries,
            p.character.recovery,
            p.character.thermal
        ),
        before
    );
    let after = w.needs_view(p);
    assert_eq!((after.dressing, after.rest), (view.dressing, view.rest));
    assert_eq!(w.craft_view(1).unwrap().active, craft.active);
    assert_eq!(p.character.progression, craft.progression);
    assert_eq!(w.survival.patches, patches);
    assert_eq!((w.survival_dirty, &w.dirty_chunks), (dirty.0, &dirty.1));
    assert_eq!(w.frontier_snapshot().unwrap(), vehicle);
    assert_eq!(scene(w).unwrap(), frame);
}
