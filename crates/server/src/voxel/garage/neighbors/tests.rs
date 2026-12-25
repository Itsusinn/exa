use super::{fixture::*, RANGE};
use crate::voxel::{fleet::Change, *};
use exa_protocol::vehicle::{VehicleAction, VehicleOperation};
use exa_simulation::vehicle::{Blocked, VehiclePose};
use std::f32::consts::FRAC_PI_4;

#[test]
fn garage_puts_the_operator_back_after_aiming() {
    let (mut w, _rx) = world();
    let pose = VehiclePose::new(CAR, 0.).unwrap();
    let id = w.frontier.fleet.create(pose, &w.terrain, &[]).unwrap();
    let inspect = request(&w, VehicleAction::Inspect { id: id.get() });
    let recover = request(
        &w,
        VehicleAction::Operate {
            target: target(&w, id),
            inventory_revision: w.players[&1].character.inventory.revision,
            operation: VehicleOperation::RecoverFrame,
        },
    );
    let (_, actors) = w.resolve_garage(&inspect).unwrap();
    assert_eq!(actors, [w.players[&1].character.body.position]);

    // A controlled overlap at the rear. Both rays are clear, so the veto
    // must come from the check after the operator has been restored.
    let feet = [37.5, 7., 31.8];
    w.players.get_mut(&1).unwrap().character.body.position = feet;
    let local = w.vehicle_neighbors(feet, 1, Some(id)).unwrap();
    assert!(local.actors.is_empty() && local.vehicles.is_empty());
    for req in [inspect, recover] {
        local
            .view(&w.terrain)
            .resolve_vehicle(
                feet,
                &req.interaction().unwrap(),
                Some((target(&w, id), pose)),
            )
            .unwrap();
        assert!(
            w.resolve_garage(&req) == Err("车身被阻挡或支承不足。"),
            "Wrong garage clearance error"
        );
    }
    let update = request(
        &w,
        VehicleAction::Operate {
            target: target(&w, id),
            inventory_revision: w.players[&1].character.inventory.revision,
            operation: VehicleOperation::Install {
                mount: exa_model::vehicle::VehicleSlot::Seat,
                source: 10,
            },
        },
    );
    let (_, actors) = w.resolve_garage(&update).unwrap();
    let assembly = w.frontier.fleet.get(id).unwrap().assembly;
    assert_eq!(
        w.frontier
            .fleet
            .replace(id, 1, Change::Service(assembly), &w.terrain, &actors),
        Err(fleet::FleetError::Blocked(Blocked::Actor))
    );
    assert_eq!(target(&w, id).revision, 1);
}

#[test]
fn full_local_buckets_and_rotated_negative_seam_without_distant_visits() {
    let (mut w, _rx) = world();
    let mut road = [AIR; 4096];
    road[6 * 256..7 * 256].fill(GRAVEL);
    for x in [-32, -16] {
        assert!(w.terrain.apply_chunk([x, 0, -16], &road));
    }
    let pose = VehiclePose::new([-15.75, 7., -8.], FRAC_PI_4).unwrap();
    let id = w.frontier.fleet.create(pose, &w.terrain, &[]).unwrap();
    let distant = car(&mut w, CAR);
    stage(&mut w, distant, Change::Board(2));
    // Outside by centre, inside by the rotated corner across column -1/-2.
    let center = [-16.5 - RANGE, 7., -8.];
    w.players.get_mut(&1).unwrap().character.body.position = center;
    w.players.get_mut(&2).unwrap().character.body.position = center;
    for i in 0..128 {
        let point = [
            center[0] + (i % 16) as f32 * 0.6,
            7.,
            -8. + (i / 16) as f32 * 0.6,
        ];
        w.spawn_test_npc(i, point);
        w.spawn_test_npc(128 + i, FAR);
    }
    let visits = w.npcs.visits();
    let local = w.vehicle_neighbors(center, 1, None).unwrap();
    eprintln!(
        "NPCs visited={}/{} actors={} rotated bounds={:?}",
        w.npcs.visits() - visits,
        w.npcs.len(),
        local.actors.len(),
        local.vehicles
    );
    assert_eq!(w.npcs.visits() - visits, 128);
    assert_eq!(local.actors.len(), 128);
    assert!(local.actors.iter().all(|p| p[0] < 0.));
    assert_eq!(local.vehicles, [pose.bounds()]);
    let both = w.vehicle_neighbors(pose.position(), 1, None).unwrap();
    assert_eq!(both.vehicles, [pose.bounds()]);
    w.frontier.fleet.recover(id, 1).unwrap();
    w.terrain.unload_column([-2, -1]);
    let unknown = w.vehicle_neighbors(pose.position(), 1, None).unwrap();
    assert_eq!(
        unknown.view(&w.terrain).check(pose, false),
        Err(Blocked::Unknown)
    );
    assert!(w
        .vehicle_neighbors(center, 1, None)
        .unwrap()
        .vehicles
        .is_empty());
    stage(&mut w, distant, Change::Leave(2));
    let walking = w.vehicle_neighbors(center, 1, None).unwrap();
    assert_eq!(walking.actors.len(), 129);
    w.players.get_mut(&2).unwrap().character.hp = 0;
    assert_eq!(
        w.vehicle_neighbors(center, 1, None).unwrap().actors.len(),
        128
    );
}

#[test]
fn world_edges_keep_both_boxes_and_invalid_origins_never_scan() {
    let (mut w, _rx) = world();
    for edge in [-WORLD_LIMIT, WORLD_LIMIT - CHUNK_EDGE] {
        let mut road = [AIR; 4096];
        road[6 * 256..7 * 256].fill(GRAVEL);
        assert!(w.terrain.apply_chunk([edge, 0, edge], &road));
        let c = edge as f32 + if edge < 0 { 2. } else { 14. };
        let center = [c, 7., c];
        let id = car(&mut w, center);
        stage(&mut w, id, Change::Board(2));
        let pose = w.frontier.fleet.get(id).unwrap().state.pose;
        let local = w.vehicle_neighbors(center, 1, None).unwrap();
        assert_eq!(local.vehicles, pose.occupancy(true).collect::<Vec<_>>());
        assert!(w
            .vehicle_neighbors(center, 1, Some(id))
            .unwrap()
            .vehicles
            .is_empty());
        stage(&mut w, id, Change::Leave(2));
        assert_eq!(
            w.vehicle_neighbors(center, 1, None).unwrap().vehicles,
            [pose.bounds()]
        );
    }
    w.spawn_test_npc(9, CAR);
    let visits = w.npcs.visits();
    for bad in [
        [CAR[0], f32::NAN, CAR[2]],
        [f32::INFINITY, 7., 0.],
        [WORLD_LIMIT as f32, 7., 0.],
        [0., 7., -(WORLD_LIMIT as f32) - 1.],
        [0., WORLD_HEIGHT as f32, 0.],
    ] {
        assert!(w.vehicle_neighbors(bad, 1, None).is_err());
    }
    let id = car(&mut w, CAR);
    w.frontier.roster = None;
    let req = request(&w, VehicleAction::Inspect { id: id.get() });
    assert!(
        w.resolve_garage(&req) == Err("居民状态不可用。"),
        "Wrong unavailable resident error"
    );
    w.vehicle_command(1, req);
    assert!(!w.vehicle_result(1).unwrap().success);
    assert_eq!(w.npcs.visits(), visits);
    assert_eq!(target(&w, id).revision, 2);
}

#[test]
fn sleeping_home_across_negative_seam_uses_current_patrol_feet() {
    use survivors::{
        patrol::{Behavior, Local},
        roster::External,
        FirstExploration,
    };

    let (mut w, _rx) = world();
    let column = [-3, -15];
    let [x, z] = column.map(|n| n * CHUNK_EDGE);
    let mut staged = Grid::unknown();
    for y in (0..WORLD_HEIGHT).step_by(CHUNK_EDGE as usize) {
        assert!(staged.apply_chunk([x, y, z], &[AIR; 4096]));
    }
    for i in x..x + CHUNK_EDGE {
        for j in z..z + CHUNK_EDGE {
            staged.set([i, 31, j], PLANK);
            staged.set([i, 36, j], BASALT);
        }
    }
    let position = [x + 8, 32, z + 11];
    staged.set(
        position,
        FurnitureKind::MedicalCabinet.block(FurnitureFacing::PosZ),
    );
    let anchor = ContainerSnapshot {
        position,
        revision: 0,
        items: vec![],
    };
    let plan = FirstExploration {
        mode: w.mode,
        seed: w.world_seed,
        column,
        known: &w.terrain,
        staged: &staged,
        generated: std::slice::from_ref(&anchor),
        spawn: w.spawn_sites.first().copied(),
        zombie: None,
    };
    let site = plan.candidates()[0];
    let [px, py, pz] = site.position();
    let center = [px, py, pz + 3.];
    assert_eq!(column_at(center), [-3, -14]);
    assert!(w
        .vehicle_neighbors(center, 1, None)
        .unwrap()
        .actors
        .is_empty());
    w.frontier
        .roster
        .as_mut()
        .unwrap()
        .create(
            &plan,
            site.identity(),
            w.clock,
            External {
                other_entities: 0,
                taken: &|_, _| false,
                occupied: &|_| false,
            },
        )
        .unwrap();
    w.terrain.blocks.extend(staged.blocks);
    w.containers.insert(position, anchor);

    let sleeping = w.vehicle_neighbors(center, 1, None).unwrap();
    assert_eq!(sleeping.actors, [site.position()]);
    let pose = VehiclePose::new(site.position(), 0.).unwrap();
    assert_eq!(
        sleeping.view(&w.terrain).check(pose, true),
        Err(Blocked::Actor)
    );
    assert!(w.vehicle_neighbors(CAR, 1, None).unwrap().actors.is_empty());

    let id = site.identity().network_id;
    let roster = w.frontier.roster.as_mut().unwrap();
    let local = Local {
        grid: &w.terrain,
        players: &[],
        others: &[],
        vehicles: &[],
    };
    // Newly created patrols stagger their first departure by identity.
    let wait = u64::from(roster.patrol(id).unwrap().facts().wait_ticks);
    for tick in 1..=wait {
        assert_eq!(roster.step(id, tick, &local).unwrap(), Behavior::Resting);
        assert_eq!(roster.patrol(id).unwrap().facts().position, site.position());
    }
    assert_eq!(
        roster.step(id, wait + 1, &local).unwrap(),
        Behavior::Walking
    );
    let moved = roster.patrol(id).unwrap().facts().position;
    eprintln!("sleeping={:?} wait={wait} moved={moved:?}", site.position());
    assert_ne!(moved, site.position());
    assert_eq!(
        w.vehicle_neighbors(center, 1, None).unwrap().actors,
        [moved]
    );
}
