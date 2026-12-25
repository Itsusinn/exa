use super::*;
use crate::frontier_data::Transfer;
use exa_model::vehicle::VehicleSlot;
use exa_protocol::vehicle::Driver;
use exa_simulation::vehicle::{drive, Neighborhood, VehiclePose};
use fleet::{Change, VehicleId};

mod binding;

fn road(mode: GameMode) -> VoxelWorld {
    let mut map = Grid::unknown();
    let mut blocks = [AIR; 4096];
    blocks[3 * 256..4 * 256].fill(GRAVEL);
    for x in [-80, -64, -16, 0, 16, 32, -WORLD_LIMIT, WORLD_LIMIT - 16] {
        for z in [-16, 0, 16, 32, 48] {
            assert!(map.apply_chunk([x, 0, z], &blocks));
            for y in (16..WORLD_HEIGHT).step_by(16) {
                assert!(map.apply_chunk([x, y, z], &[AIR; 4096]));
            }
        }
    }
    let mut w = VoxelWorld::with_map(SEED, map).unwrap();
    w.mode = mode;
    w.ground.items_for_test_mut().clear();
    w.npcs.clear();
    w
}

fn park(w: &mut VoxelWorld, x: f32, z: f32) -> VehicleId {
    let pose = VehiclePose::new([x, 4., z], 0.).unwrap();
    let others: Vec<_> = w
        .players
        .values()
        .map(|p| p.character.body.position)
        .collect();
    w.frontier.fleet.create(pose, &w.terrain, &others).unwrap()
}

fn change(w: &mut VoxelWorld, id: VehicleId, change: Change) {
    let fleet = &mut w.frontier.fleet;
    let rev = fleet.get(id).unwrap().revision;
    fleet.replace(id, rev, change, &w.terrain, &[]).unwrap();
}

fn assemble(w: &mut VoxelWorld) -> VehicleId {
    let id = park(w, 5., 6.);
    install(w, id);
    id
}

fn install(w: &mut VoxelWorld, id: VehicleId) {
    for slot in VehicleSlot::ALL {
        let v = w.frontier.fleet.get(id).unwrap();
        let mut next = v.assembly;
        next.install(v.service_context(), slot, slot.part())
            .unwrap();
        change(w, id, Change::Service(next));
    }
}

// Seat changes here are staged directly, never via a player command.
fn board(w: &mut VoxelWorld, id: VehicleId) {
    change(w, id, Change::Board(2));
    let feet = w
        .frontier
        .fleet
        .driven_by(2)
        .unwrap()
        .state
        .pose
        .driver_feet();
    put(w, 2, feet);
    let p = w.players.get_mut(&2).unwrap();
    p.character.yaw = -1.25;
    p.character.pitch = 0.75;
}

fn drive_once(w: &mut VoxelWorld) -> drive::DriveStep {
    let v = w.frontier.fleet.driven_by(2).unwrap();
    let id = v.id;
    let center = v.state.pose.position();
    let area = exa_simulation::equipment::CollisionBox {
        min: center.map(|n| n - 4.),
        max: center.map(|n| n + 4.),
    };
    let others: Vec<_> = w.frontier.fleet.obstacles(area, Some(id)).collect();
    let near = Neighborhood {
        map: &w.terrain,
        actors: &[w.players[&1].character.body.position],
        vehicles: &others,
    };
    let step = drive::step(
        &near,
        v.state,
        v.assembly,
        PlayerInput {
            forward: 1.,
            ..Default::default()
        },
    )
    .unwrap();
    assert_eq!(step.spent_millijoules, 0);
    change(w, id, Change::Drive { driver: 2, step });
    put(w, 2, step.state.pose.driver_feet());
    step
}

fn ids(rows: &PublicScene) -> Vec<u64> {
    rows.vehicles().iter().map(|v| v.target.id).collect()
}

#[test]
fn sandbox_negative_corner_uses_footprint_and_deduplicates_without_sent_terrain() {
    let mut w = road(GameMode::Sandbox);
    let (tx, _rx) = mpsc::channel(4);
    w.register_player(1, tx).unwrap();
    let _peer = login(&mut w, 2);
    put(&mut w, 1, [-0.5, 4., 48.5]); // [-1,3], lower corner [-4,0]
    put(&mut w, 2, [-74., 4., -8.]); // [-5,-1]
    let cross = park(&mut w, -64.25, -0.25);
    let outside = park(&mut w, -68., 6.);
    let middle = park(&mut w, 0., 16.);
    let v = w.frontier.fleet.get(cross).unwrap();
    assert_eq!(column_at(v.state.pose.position()), [-5, -1]);
    assert!(w.frontier.roster.is_none());
    assert!(w.players[&1].view.sent_columns.is_empty());
    let before = w.frontier_snapshot().unwrap();
    assert_eq!(ids(&scene(&w, 1)), [cross.get(), middle.get()]);
    assert_eq!(ids(&scene(&w, 2)), [cross.get(), outside.get()]);
    assert_eq!(w.frontier_snapshot().unwrap(), before);
    assert!(w.players[&1].view.sent_columns.is_empty());
    assert!(w.frontier.roster.is_none());
}

#[test]
fn falling_over_unknown_columns_and_both_world_edges() {
    let mut w = road(GameMode::Survival);
    let _peer = login(&mut w, 1);
    let limit = WORLD_LIMIT as f32;
    let low = park(&mut w, -limit + 2., 5.);
    let high = park(&mut w, limit - 2., 5.);
    let known = w.terrain.columns();
    for (x, id) in [(-limit, low), (limit - 0.5, high)] {
        put(&mut w, 1, [x, -0.5, 4.]);
        w.players.get_mut(&1).unwrap().character.body.grounded = false;
        assert_eq!(ids(&scene(&w, 1)), [id.get()]);
    }
    put(&mut w, 1, [limit - 20., 7., 4.]);
    assert!(!w
        .terrain
        .has_column(column_at(w.players[&1].character.body.position)));
    assert_eq!(ids(&scene(&w, 1)), [high.get()]);
    for pos in [
        [limit, 4., 0.],
        [-limit - 1., 4., 0.],
        [0., f32::INFINITY, 0.],
        [0., 4., f32::MAX],
    ] {
        put(&mut w, 1, pos);
        let frame = actors(&w, 1);
        assert!(w.public_scene(1, &frame).is_err());
    }
    assert_eq!(w.terrain.columns(), known);
}

#[test]
fn driving_out_of_view_retains_the_seat_until_parking() {
    let mut w = road(GameMode::Survival);
    let _a = login(&mut w, 1);
    let _b = login(&mut w, 2);
    put(&mut w, 1, [-0.5, 4., 48.5]);
    let near = park(&mut w, -8., 16.);
    let id = assemble(&mut w);
    let far = park(&mut w, 14., -8.);
    let v = w.frontier.fleet.get(id).unwrap();
    let mut next = v.assembly;
    let fuel = next.load_one(v.service_context(), "exa:plank").unwrap();
    next.impact(VehicleSlot::RearAxle, 3200).unwrap();
    let ledger = w
        .frontier
        .energy
        .preview(Transfer::Load("exa:plank"), 0, fuel)
        .unwrap();
    change(&mut w, id, Change::Service(next));
    w.frontier.energy = ledger;
    board(&mut w, id);
    let initial = scene(&w, 1);
    assert_eq!(ids(&initial), [near.get(), id.get()]);
    for _ in 0..60 {
        assert_eq!(drive_once(&mut w).stop, None);
    }
    let v = w.frontier.fleet.driven_by(2).unwrap();
    assert!(v.state.pose.bounds().max[2] < 0.);
    let before = w.frontier_snapshot().unwrap();
    let remote = scene(&w, 1);
    assert_eq!(ids(&remote), [near.get(), id.get()]);
    let local = scene(&w, 2);
    assert_eq!(ids(&local), [near.get(), id.get(), far.get()]);
    let row = remote.vehicle(id.get()).unwrap();
    assert_eq!(Some(row), local.vehicle(id.get()));
    assert_eq!(
        row.driver,
        Some(Driver {
            player_id: 2,
            yaw: -1.25,
            pitch: 0.75
        })
    );
    assert_eq!(row.yaw, 0.);
    assert_eq!(row.anchor, v.state.pose.position());
    assert_eq!(row.target.revision, v.revision);
    assert_eq!(row.speed_mm_s, drive::PEDAL_MM_S);
    assert_eq!(row.durability[1], Some(88));
    assert_eq!(row.fuel_millijoules, fuel);
    assert_eq!(w.frontier_snapshot().unwrap(), before);
    assert_ne!(row.anchor, initial.vehicle(id.get()).unwrap().anchor);

    change(&mut w, id, Change::Leave(2));
    put(&mut w, 2, [8., 4., -3.]);
    assert_eq!(ids(&scene(&w, 1)), [near.get()]);
    let parked = scene(&w, 2);
    let stopped = parked.vehicle(id.get()).unwrap();
    assert_eq!(stopped.driver, None);
    assert_eq!(stopped.speed_mm_s, 0);
    assert_eq!(stopped.anchor, row.anchor);
    assert_eq!(stopped.target.revision, row.target.revision + 1);
}

#[test]
fn multiple_drivers_merge_by_vehicle_id_including_for_a_dead_recipient() {
    let mut w = road(GameMode::Survival);
    let _a = login(&mut w, 1);
    let _b = login(&mut w, 2);
    let _c = login(&mut w, 3);
    put(&mut w, 1, [-0.5, 4., 48.5]);
    let remote = park(&mut w, 21., -7.);
    install(&mut w, remote);
    let local = park(&mut w, 14., 7.);
    let second = assemble(&mut w);
    board(&mut w, second);
    change(&mut w, remote, Change::Board(3));
    let pose = w.frontier.fleet.driven_by(3).unwrap().state.pose;
    put(&mut w, 3, pose.driver_feet());
    let rows = scene(&w, 1);
    assert_eq!(ids(&rows), [remote.get(), local.get(), second.get()]);
    assert_eq!(rows.vehicles()[0].driver.unwrap().player_id, 3);
    assert_eq!(rows.vehicles()[2].driver.unwrap().player_id, 2);
    w.players
        .get_mut(&1)
        .unwrap()
        .hurt(injury::Damage::OutOfWorld);
    w.end_life(1);
    assert!(w.awaiting_successor(1));
    assert_eq!(scene(&w, 1), rows);
}

#[test]
fn collision_leaves_an_occupied_broken_axle_at_rest() {
    let mut w = road(GameMode::Survival);
    let _a = login(&mut w, 1);
    let _b = login(&mut w, 2);
    let id = assemble(&mut w);
    let mut next = w.frontier.fleet.get(id).unwrap().assembly;
    next.impact(VehicleSlot::FrontAxle, 11900).unwrap();
    change(&mut w, id, Change::Service(next));
    board(&mut w, id);
    w.terrain.set([5, 4, -1], STONE);
    assert!((0..60).any(|_| drive_once(&mut w).impact.is_some()));
    let rows = scene(&w, 1);
    let car = rows.vehicle(id.get()).unwrap();
    assert_eq!(car.durability[0], Some(0));
    assert_eq!(car.speed_mm_s, 0);
    assert_eq!(car.driver.unwrap().player_id, 2);
}
