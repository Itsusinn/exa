use crate::voxel::{
    fleet::{Change, VehicleId},
    *,
};
use exa_model::vehicle::{AssemblyFields, VehicleAssembly};
use exa_protocol::vehicle::{VehicleAction, VehicleRequest, VehicleTarget};
use exa_simulation::vehicle::VehiclePose;

pub(super) const CAR: [f32; 3] = [37.5, 7., 30.5];
pub(super) const FAR: [f32; 3] = [25.5, 7., 42.5];

pub(super) fn world() -> (VoxelWorld, [mpsc::Receiver<ServerMessage>; 2]) {
    let mut w = VoxelWorld::fixture(12345);
    w.npcs.clear();
    w.mode = GameMode::Survival;
    let channels = [1, 2].map(|id| {
        let (tx, rx) = mpsc::channel(512);
        w.register_profile(id, [id as u8 + 6; 16], format!("driver-{id}"), tx)
            .unwrap();
        let p = w.players.get_mut(&id).unwrap();
        p.character.body.position = if id == 1 { [37.5, 7., 33.5] } else { FAR };
        p.character.yaw = 0.;
        p.character.pitch = -0.4;
        rx
    });
    (w, channels)
}

pub(super) fn request(w: &VoxelWorld, action: VehicleAction) -> VehicleRequest {
    VehicleRequest {
        player_id: 1,
        generation: w.players[&1].character.life.generation,
        request_id: w.vehicle_result(1).map_or(1, |r| r.request_id + 1),
        yaw: 0.,
        pitch: -0.4,
        action,
    }
}

pub(super) fn target(w: &VoxelWorld, id: VehicleId) -> VehicleTarget {
    VehicleTarget {
        id: id.get(),
        revision: w.frontier.fleet.get(id).unwrap().revision,
    }
}

// Controlled fixture changes only. The actual boarding and driving sequence
// in journey.rs uses fresh actor sets and the revision from the checked request.
pub(super) fn stage(w: &mut VoxelWorld, id: VehicleId, change: Change) {
    let revision = target(w, id).revision;
    w.frontier
        .fleet
        .replace(id, revision, change, &w.terrain, &[])
        .unwrap();
}

pub(super) fn car(w: &mut VoxelWorld, position: [f32; 3]) -> VehicleId {
    let pose = VehiclePose::new(position, 0.).unwrap();
    let id = w.frontier.fleet.create(pose, &w.terrain, &[]).unwrap();
    let assembly = VehicleAssembly::from_fields(AssemblyFields {
        front_axle: Some(100),
        rear_axle: Some(100),
        seat: Some(100),
        engine: Some(100),
        cargo_box: Some(100),
        fuel_millijoules: 60_000_000,
    })
    .unwrap();
    stage(w, id, Change::Service(assembly));
    id
}
