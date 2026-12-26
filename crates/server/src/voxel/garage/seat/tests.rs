//! Only setup uses Fleet directly. Exercise both commands through the
//! authenticated world entry, even with only the regression module wired in.
use super::super::*;
use crate::voxel::test_fixture::{driving, stack};
use exa_model::vehicle::{VehiclePart, VehicleSlot};
use exa_protocol::vehicle::VehicleOperation;
use exa_simulation::vehicle::VehiclePose;
use fleet::{Change, Vehicle, MAX_REVISION};

mod gates;
mod journey;
mod selection;

type Peer = mpsc::Receiver<ServerMessage>;
const PARK: [f32; 3] = [37.5, 7., 30.5];
const DOOR: [f32; 3] = [37.5, 7., 32.2];
const LEAVE: VehicleAction = VehicleAction::Leave { id: 1 };
const MOUNTS: [(VehicleSlot, u8); 3] = [
    (VehicleSlot::FrontAxle, 10),
    (VehicleSlot::RearAxle, 11),
    (VehicleSlot::Seat, 12),
];

fn login(w: &mut VoxelWorld, id: u32) -> Peer {
    // As in driving tests, avoid streaming new columns during world ticks.
    let (tx, rx) = mpsc::channel(4);
    w.register_profile(id, [id as u8 + 6; 16], format!("driver-{id}"), tx)
        .unwrap();
    rx
}

fn car(w: &VoxelWorld) -> &Vehicle {
    w.frontier.fleet.get(VehicleId::new(1).unwrap()).unwrap()
}

fn stage(w: &mut VoxelWorld, change: Change) {
    let id = car(w).id;
    driving::change(w, id, change);
}

fn world() -> (VoxelWorld, Peer) {
    let mut w = driving::world();
    w.spawn_sites = vec![[28.5, 7., 32.5], [32.5, 7., 32.5]];
    let rx = login(&mut w, 1);
    let p = w.players.get_mut(&1).unwrap();
    p.character.body = Body {
        position: DOOR,
        grounded: true,
        ..Default::default()
    };
    p.character.yaw = 0.;
    p.character.pitch = -0.4;
    let pose = VehiclePose::new(PARK, 0.).unwrap();
    w.frontier.fleet.create(pose, &w.terrain, &[DOOR]).unwrap();
    let row = car(&w);
    let mut assembly = row.assembly;
    for slot in VehicleSlot::ALL {
        assembly
            .install(row.service_context(), slot, slot.part())
            .unwrap();
    }
    stage(&mut w, Change::Service(assembly));
    w.take_survival_dirty();
    (w, rx)
}

impl VoxelWorld {
    pub(crate) fn seat_command_fixture() -> (Self, Peer, VehicleTarget) {
        let (w, peer) = world();
        let car = target(&w);
        (w, peer, car)
    }
}

fn target(w: &VoxelWorld) -> VehicleTarget {
    VehicleTarget {
        id: 1,
        revision: car(w).revision,
    }
}

fn request(w: &VoxelWorld, id: u32, action: VehicleAction) -> VehicleRequest {
    let p = &w.players[&id];
    VehicleRequest {
        player_id: id,
        generation: p.character.life.generation,
        request_id: p
            .actions
            .garage
            .reply
            .as_ref()
            .map_or(1, |r| r.request_id + 1),
        yaw: p.character.yaw,
        pitch: p.character.pitch,
        action,
    }
}

fn board(w: &VoxelWorld) -> VehicleRequest {
    request(w, 1, VehicleAction::Board { target: target(w) })
}

fn place_frame(w: &mut VoxelWorld, ground: [i32; 3]) -> &VehicleResult {
    let bag = &mut w.players.get_mut(&1).unwrap().character.inventory;
    bag.slots[9] = Some(stack(VehiclePart::Frame.item_id(), 1));
    for (mount, source) in MOUNTS {
        bag.slots[source as usize] = Some(stack(mount.part().item_id(), 1));
    }
    let action = VehicleAction::PlaceFrame {
        ground,
        source: 9,
        inventory_revision: bag.revision,
    };
    let mut place = request(w, 1, action);
    place.pitch = -(exa_simulation::EYE_HEIGHT / 3.).atan();
    w.vehicle_command(1, place);
    let reply = w.vehicle_result(1).unwrap();
    assert!(reply.success && reply.valid(), "{reply:?}");
    reply
}

fn operation(w: &VoxelWorld, target: VehicleTarget, operation: VehicleOperation) -> VehicleRequest {
    request(
        w,
        1,
        VehicleAction::Operate {
            target,
            inventory_revision: w.players[&1].character.inventory.revision,
            operation,
        },
    )
}

fn inspect(w: &mut VoxelWorld, id: u32) {
    let req = request(w, id, VehicleAction::Inspect { id: 1 });
    w.vehicle_command(id, req);
    let r = w.vehicle_result(id).unwrap();
    assert!(r.success && r.valid(), "{r:?}");
    assert_eq!(r.request_id, req.request_id);
    assert_eq!(w.vehicle_cargo(id).unwrap().target, target(w));
}

fn queue(w: &mut VoxelWorld, id: u32, input: PlayerInput) {
    let p = &w.players[&id];
    w.input_for_life(
        id,
        p.character.life.generation,
        p.connection.inputs.received + 1,
        input,
    )
    .unwrap();
}

fn send_preserving_context(w: &mut VoxelWorld, req: VehicleRequest) -> &VehicleResult {
    let id = req.player_id;
    let p = &w.players[&id];
    let view = (p.character.yaw, p.character.pitch);
    let life = p.character.life;
    let bag = p.character.inventory.clone();
    let watermarks = (p.connection.inputs.received, p.connection.inputs.last_seq);
    let dialogue = w.community_receipt(id).cloned();
    let energy = w.frontier.energy;
    w.vehicle_command(id, req);
    let r = w.vehicle_result(id).unwrap();
    assert!(r.valid(), "{req:?} -> {r:?}");
    assert_eq!(r.request_id, req.request_id);
    let p = &w.players[&id];
    assert_eq!((p.character.yaw, p.character.pitch), view);
    assert_eq!(p.character.life, life);
    assert_eq!(p.character.inventory, bag);
    assert_eq!(
        (p.connection.inputs.received, p.connection.inputs.last_seq),
        watermarks
    );
    assert_eq!(w.community_receipt(id), dialogue.as_ref());
    assert_eq!(w.frontier.energy, energy);
    r
}

fn switch(w: &mut VoxelWorld, req: VehicleRequest) {
    assert_eq!(req.player_id, 1);
    let boarding = matches!(req.action, VehicleAction::Board { .. });
    let row = car(w);
    let pose = row.state.pose;
    let feet = if boarding {
        pose.driver_feet()
    } else {
        driving::exit(w, 1).unwrap()
    };
    let revision = row.revision + 1;
    let token = w.players[&1].actions.sight_token.clone();
    let cargo = row.cargo.clone();
    let assembly = row.assembly;
    w.take_survival_dirty();
    let r = send_preserving_context(w, req);
    assert!(r.success && !r.message.is_empty(), "{req:?} -> {r:?}");
    assert_eq!((r.id, r.revision), (Some(1), Some(revision)));
    let row = car(w);
    assert_eq!(row.revision, revision);
    assert_eq!(row.driver, boarding.then_some(1));
    assert_eq!(w.frontier.fleet.driven_by(1), boarding.then_some(row));
    assert_eq!(row.state.pose, pose);
    assert_eq!(row.state.speed_mm_s(), 0);
    assert_eq!(row.assembly, assembly);
    assert_eq!(row.cargo, cargo);
    let p = &w.players[&1];
    assert_eq!(
        p.character.body,
        Body {
            position: feet,
            velocity: [0.; 3],
            grounded: !boarding
        }
    );
    assert!(!p.actions.flying);
    assert_eq!(p.actions.garage.selection, Selection::Closed);
    assert!(std::sync::Arc::ptr_eq(&token, &p.actions.sight_token));
    assert!(p.connection.inputs.inbox.is_empty());
    assert!(w.take_survival_dirty());
}

fn reject(w: &mut VoxelWorld, req: VehicleRequest) {
    let id = req.player_id;
    let facts = |w: &VoxelWorld| {
        let p = &w.players[&id];
        (
            w.frontier.fleet.snapshot(),
            car(w).state,
            car(w).driver,
            w.frontier.fleet.driven_by(id).map(|v| v.id),
            w.survival_dirty,
            p.character.body,
            p.actions.flying,
            p.actions.edit_after,
            (
                p.actions.teleport,
                p.connection.pipe_reply.clone(),
                p.actions.open_container,
                p.rest_view(),
            ),
            p.connection.inputs.inbox.clone(),
            p.actions.garage.selection,
        )
    };
    let before = facts(w);
    let r = send_preserving_context(w, req);
    assert!(!r.success, "{req:?} -> {r:?}");
    assert_eq!(r.revision, None);
    assert_eq!(facts(w), before);
}

#[test]
fn inspected_stationary_car_boards_then_exits_during_cooldown() {
    let (mut w, _rx) = world();
    inspect(&mut w, 1);
    let p = w.players.get_mut(&1).unwrap();
    p.character.body.velocity = [0.4, 0., 0.];
    p.character.yaw = 1.2;
    p.swing(0);
    let mut req = board(&w);
    req.yaw = 0.;
    switch(&mut w, req);
    assert_eq!(w.players[&1].actions.edit_after, w.tick + 6);
    assert_eq!(w.players[&1].pending_sounds(), 1);
    let mut leave = request(&w, 1, LEAVE);
    leave.pitch = 1.5;
    switch(&mut w, leave);
    assert_eq!(w.players[&1].actions.edit_after, w.tick + 6);
}

#[test]
fn occupied_correct_seat_leaves_without_inspect_or_gaze() {
    let (mut w, _rx) = world();
    stage(&mut w, Change::Board(1));
    let feet = car(&w).state.pose.driver_feet();
    w.players.get_mut(&1).unwrap().character.body = Body {
        position: feet,
        ..Default::default()
    };
    let mut req = request(&w, 1, LEAVE);
    req.pitch = 1.5;
    switch(&mut w, req);
}
