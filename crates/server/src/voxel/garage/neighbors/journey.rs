use super::{fixture::*, Neighbors};
use crate::voxel::{
    fleet::{Change, VehicleId},
    *,
};
use exa_protocol::vehicle::{VehicleAction, VehicleRequest};
use exa_simulation::vehicle::{
    drive::{self, Boost, DriveError, DriveStep, Stop},
    interaction::{Intent, InteractionError},
    Blocked, Neighborhood,
};

fn boarding(
    w: &VoxelWorld,
    id: VehicleId,
    req: &VehicleRequest,
) -> Result<Neighbors, InteractionError> {
    let row = w.frontier.fleet.get(id).unwrap();
    let feet = w.players[&1].character.body.position;
    let local = w.vehicle_neighbors(feet, 1, Some(id)).unwrap();
    let near = local.view(&w.terrain);
    let current = (target(w, id), row.state.pose);
    assert_eq!(
        near.resolve_vehicle(
            feet,
            &req.interaction().ok_or(InteractionError::InvalidRequest)?,
            Some(current)
        )?,
        Intent::Board(current.0)
    );
    near.access(row.state.pose, feet)?;
    Ok(local)
}

fn current(w: &VoxelWorld) -> Neighbors {
    let row = w.frontier.fleet.driven_by(1).unwrap();
    w.vehicle_neighbors(row.state.pose.position(), 1, Some(row.id))
        .unwrap()
}

fn advance(w: &mut VoxelWorld, input: PlayerInput) -> DriveStep {
    let local = current(w);
    let row = w.frontier.fleet.driven_by(1).unwrap();
    let (id, revision) = (row.id, row.revision);
    let step = drive::step(&local.view(&w.terrain), row.state, row.assembly, input).unwrap();
    assert_eq!(step.stop, None);
    let done = w
        .frontier
        .fleet
        .replace(
            id,
            revision,
            Change::Drive { driver: 1, step },
            &w.terrain,
            &local.actors,
        )
        .unwrap();
    assert_eq!(done.state, step.state);
    assert_eq!(done.revision, revision + 1);
    assert_eq!(w.frontier.fleet.get(id).unwrap().assembly, step.assembly);
    w.players.get_mut(&1).unwrap().character.body.position = done.state.pose.driver_feet();
    step
}

#[test]
fn board_rechecks_live_revision_ray_and_transfer_before_commit() {
    let (mut w, _rx) = world();
    let id = car(&mut w, CAR);
    w.players.get_mut(&1).unwrap().character.body.position = [37.5, 7., 32.2];
    let aim = |w: &VoxelWorld| {
        request(
            w,
            VehicleAction::Board {
                target: target(w, id),
            },
        )
    };
    let stale = aim(&w);
    let preview = boarding(&w, id, &stale).unwrap();
    assert!(preview.actors.is_empty() && preview.vehicles.is_empty());
    let assembly = w.frontier.fleet.get(id).unwrap().assembly;
    stage(&mut w, id, Change::Service(assembly));
    assert_eq!(
        boarding(&w, id, &stale).err(),
        Some(InteractionError::TargetMismatch)
    );
    let req = aim(&w);
    let mut miss = req;
    miss.yaw = std::f32::consts::PI;
    assert_eq!(
        boarding(&w, id, &miss).err(),
        Some(InteractionError::NotVisible)
    );
    assert!(boarding(&w, id, &req).is_ok());

    // Outside the ray and footprint, but inside the standing reservation.
    let h = w.spawn_test_npc(3, [37.5, 7., 32.65]);
    assert_eq!(
        boarding(&w, id, &req).err(),
        Some(InteractionError::Blocked(Blocked::Actor))
    );
    assert!(w.frontier.fleet.driven_by(1).is_none());
    w.npcs.update(h, |n| n.body.position = [37.5, 7., 31.8]);
    assert_eq!(
        boarding(&w, id, &req).err(),
        Some(InteractionError::NotVisible)
    );
    w.npcs.update(h, |n| n.body.position = FAR);
    let fresh = boarding(&w, id, &req).unwrap();
    assert!(fresh.actors.is_empty());
    let VehicleAction::Board { target } = req.action else {
        unreachable!()
    };
    w.frontier
        .fleet
        .replace(
            id,
            target.revision,
            Change::Board(1),
            &w.terrain,
            &fresh.actors,
        )
        .unwrap();
    assert_eq!(w.frontier.fleet.driven_by(1).unwrap().id, id);
}

#[test]
fn boosted_negative_seam_trip_stops_and_waits_for_a_real_exit() {
    let (mut w, _rx) = world();
    let mut road = [AIR; 4096];
    road[6 * 256..7 * 256].fill(GRAVEL);
    for x in [-32, -16] {
        for z in [-32, -16, 0] {
            assert!(w.terrain.apply_chunk([x, 0, z], &road));
        }
    }
    let id = car(&mut w, [-16., 7., 1.5]);
    w.players.get_mut(&1).unwrap().character.body.position = [-16., 7., 3.2];
    let ticket = target(&w, id);
    let req = request(&w, VehicleAction::Board { target: ticket });
    let checked = boarding(&w, id, &req).unwrap();
    let boarded = w
        .frontier
        .fleet
        .replace(
            id,
            ticket.revision,
            Change::Board(1),
            &w.terrain,
            &checked.actors,
        )
        .unwrap();
    w.players.get_mut(&1).unwrap().character.body.position = boarded.state.pose.driver_feet();

    let gas = PlayerInput {
        forward: 1.,
        sprint: true,
        ..Default::default()
    };
    for _ in 0..70 {
        advance(&mut w, gas);
    }
    let row = w.frontier.fleet.get(id).unwrap();
    let (state, assembly) = (row.state, row.assembly);
    assert_eq!(state.speed_mm_s(), drive::BOOST_MM_S);
    assert_eq!(column_at(state.pose.position()), [-1, -1]);
    let [x, y, z] = state.pose.position();
    // First half (0.175 m) clears, second half hits. This NPC is outside
    // the boarding query. Compare against the complete non-driver population.
    let obstacle = [
        x,
        y,
        state.pose.bounds().min[2] - exa_simulation::RADIUS - 0.27,
    ];
    let h = w.spawn_test_npc(9, obstacle);
    let local = current(&w);
    assert_eq!(local.actors, [obstacle]);
    assert!(local.vehicles.is_empty());
    let near = local.view(&w.terrain);
    let half = near.try_step(state.pose, [x, z - 0.175], 0., true).unwrap();
    let blocked = drive::step(&near, state, assembly, gas).unwrap();
    eprintln!(
        "boost start={state:?} first half={half:?} npc={obstacle:?} stop={:?} spent={} mJ",
        blocked.stop, blocked.spent_millijoules
    );
    let all = Neighborhood {
        map: &w.terrain,
        actors: &[FAR, obstacle],
        vehicles: &[],
    };
    assert_eq!(blocked, drive::step(&all, state, assembly, gas).unwrap());
    assert_eq!(blocked.stop, Some(Stop::Blocked(Blocked::Actor)));
    assert_eq!(blocked.state.pose, state.pose);
    assert_eq!(blocked.spent_millijoules, 0);
    assert_eq!(blocked.assembly, assembly);
    assert_eq!(
        drive::step(
            &near,
            state,
            assembly,
            PlayerInput {
                forward: f32::NAN,
                ..gas
            }
        ),
        Err(DriveError::InvalidInput)
    );
    // Discard the trial, change the live index, and retry from the same facts.
    w.npcs.despawn(h);
    assert_eq!(advance(&mut w, gas).boost, Boost::Active);
    let brake = PlayerInput {
        jump: true,
        ..Default::default()
    };
    for _ in 0..30 {
        advance(&mut w, brake);
    }
    let row = w.frontier.fleet.get(id).unwrap();
    assert_eq!(row.state.speed_mm_s(), 0);
    let (pose, revision) = (row.state.pose, row.revision);
    assert!(pose.position()[2] < -16.);
    let mut exits = Vec::new();
    for i in 0..4 {
        let feet = current(&w).view(&w.terrain).exit(pose).unwrap();
        let handle = w.spawn_test_npc(10 + i, feet);
        exits.push((feet, handle));
    }
    let blocked = current(&w).view(&w.terrain).exit(pose);
    eprintln!("occupied exits={exits:?} revision={revision} result={blocked:?}");
    assert_eq!(blocked, Err(Blocked::NoExit));
    assert_eq!(w.frontier.fleet.driven_by(1).unwrap().revision, revision);
    let (released, handle) = exits[2];
    w.npcs.despawn(handle);
    let local = current(&w);
    let feet = local.view(&w.terrain).exit(pose).unwrap();
    assert_eq!(feet, released);
    w.frontier
        .fleet
        .replace(id, revision, Change::Leave(1), &w.terrain, &local.actors)
        .unwrap();
    w.players.get_mut(&1).unwrap().character.body.position = feet;
    assert!(w.frontier.fleet.driven_by(1).is_none());
    let after = w.vehicle_neighbors(feet, 2, None).unwrap();
    assert!(after.actors.contains(&feet));
    assert_eq!(after.vehicles, [pose.bounds()]);
    eprintln!("board={ticket:?} boosted={state:?} parked={pose:?} exit={feet:?}");
}
