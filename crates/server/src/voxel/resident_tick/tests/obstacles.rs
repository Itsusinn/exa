use super::*;
use exa_model::vehicle::VehicleSlot;
use exa_simulation::{vehicle::VehiclePose, EYE_HEIGHT, RADIUS};
use fleet::{Change, VehicleId};

#[test]
fn second_mover_reads_the_first_movers_new_reservation() {
    let mut a = record(Faction::ValleyAid, [-21.5, 15., -8.5]);
    a.patrol.end = [-21, 15, -9];
    a.patrol.position[0] = -21.1;
    let mut b = record(Faction::RoadCrew, [-19.5, 15., -8.5]);
    b.patrol.end = a.patrol.end;
    let first = a.patrol.identity.network_id;
    let second = b.patrol.identity.network_id;
    assert!(first < second);
    let mut w = flat(vec![b, a]);
    let mut peer = [login(&mut w, 1)];
    put(&mut w, 1, [-11., 15., -8.5]);
    // The shared destination is clear before this tick. A stale Local
    // would let both approach even though the first just reserved it.
    let data = w.resident_local(second).unwrap();
    let mut stale = roster(&w).patrol(second).unwrap();
    assert_eq!(
        stale.step(1, &data.local(&w.terrain)),
        survivors::patrol::Behavior::Walking
    );
    step(&mut w, &mut peer);
    let x = facts(&w, first).position[0];
    assert!(x > a.patrol.position[0] && -20.5 - x < 2. * RADIUS);
    assert_eq!(facts(&w, second), b.patrol);
    println!(
        "reservation first_x={x} second_x={} stale_second_x={}",
        b.patrol.position[0],
        stale.facts().position[0]
    );
    let data = w.resident_local(second).unwrap();
    assert_eq!(data.local(&w.terrain).others, &[facts(&w, first).position]);
}

#[test]
fn sleeping_neighbor_and_zombie_are_solid_without_global_visits() {
    let a = record(Faction::ValleyAid, START);
    let mut b = record(Faction::RoadCrew, [-17.5, 15., -7.5]);
    b.patrol.wait_ticks = 12;
    let mut w = flat(vec![a, b]);
    let mut peer = [login(&mut w, 1)];
    // Exactly 32 m from A, farther from B and the zombie.
    put(&mut w, 1, [14.5, 15., -8.5]);
    let zombie = [-18.5, 15., -8.5];
    w.spawn_test_npc(5, zombie);
    for i in 0..512 {
        w.spawn_test_npc(100 + i, [1000. + i as f32, 15., 1000.]);
    }
    let id = a.patrol.identity.network_id;
    let before = w.npcs.visits();
    assert_eq!(w.active_residents(), [id]);
    let data = w.resident_local(id).unwrap();
    let local = data.local(&w.terrain);
    assert_eq!(local.others.len(), 2);
    assert!(local.others.contains(&zombie));
    assert!(local.others.contains(&b.patrol.position));
    assert_eq!(w.npcs.visits() - before, 1);
    step(&mut w, &mut peer);
    assert_eq!(facts(&w, id), a.patrol);
    assert_eq!(facts(&w, b.patrol.identity.network_id), b.patrol);
    assert!(w.npcs.visits() - before < 100);
    println!(
        "indexed NPCs={} local_visits=1 including_tick={}",
        w.npcs.len(),
        w.npcs.visits() - before
    );
}

#[test]
fn sleeping_zombie_then_parked_frame_hold_the_route_until_removed() {
    let (mut w, id, mut peer) = room();
    put(&mut w, 1, [14.5, 15., -8.5]);
    let end = [-17.5, 15., -7.5];
    let h = w.spawn_test_npc(5, end);
    step(&mut w, &mut peer);
    assert_eq!(w.npcs.npc(h).body.position, end);
    assert_eq!(facts(&w, id).position, START);
    w.npcs.despawn(h);
    let pose = VehiclePose::new([-17.5, 15., -6.9], 0.).unwrap();
    let car = w.frontier.fleet.create(pose, &w.terrain, &[START]).unwrap();
    step(&mut w, &mut peer);
    assert_eq!(facts(&w, id).position, START);
    w.frontier.fleet.recover(car, 1).unwrap();
    step(&mut w, &mut peer);
    assert_ne!(facts(&w, id).position, START);
}

#[test]
fn crowd_rejects_whole_local_only_for_this_resident() {
    let a = record(Faction::ValleyAid, START);
    let b = record(Faction::RoadCrew, [-4.5, 15., -8.5]);
    let mut w = flat(vec![a, b]);
    let mut peer = [login(&mut w, 1)];
    put(&mut w, 1, NEAR);
    let id = a.patrol.identity.network_id;
    step(&mut w, &mut peer);
    assert!(greeting(&w, id));
    let frozen = facts(&w, id);
    let other = facts(&w, b.patrol.identity.network_id);
    // Synthetic dense bucket, not a claim that 129 bodies can pack here.
    for i in 0..LOCAL_LIMIT {
        w.spawn_test_npc(100 + i as u32, [-19., 15., -8.5]);
    }
    let data = w.resident_local(id).unwrap();
    assert_eq!(data.local(&w.terrain).others.len(), LOCAL_LIMIT);
    w.spawn_test_npc(99, [-19., 15., -8.5]);
    assert!(w.resident_local(id).is_none());
    step(&mut w, &mut peer);
    assert!(!greeting(&w, id));
    assert_eq!(facts(&w, id), frozen);
    assert_ne!(
        facts(&w, b.patrol.identity.network_id).position,
        other.position
    );
    w.npcs.clear();
    step(&mut w, &mut peer);
    assert!(greeting(&w, id));
}

#[test]
fn live_zombie_and_ineligible_walker_each_occlude_the_visitor() {
    let (mut w, id, mut peer) = room();
    put(&mut w, 1, NEAR);
    let middle = [-16., 15., -8.5];
    let h = w.spawn_test_npc(5, middle);
    step(&mut w, &mut peer);
    assert!(!greeting(&w, id));
    let data = w.resident_local(id).unwrap();
    assert_eq!(
        data.local(&w.terrain).others,
        &[w.npcs.npc(h).body.position]
    );
    w.npcs.despawn(h);
    let (tx, rx) = mpsc::channel(4);
    w.register_at(2, tx, middle).unwrap(); // no profile
    assert!(w.rejected_step(2).survival.is_some());
    assert!(rx.is_empty() && peer[0].is_empty());
    assert!(!greeting(&w, id));
    w.unregister_player(2);
    w.restart_inline_after_skip();
    // A real but already closed connection is likewise ineligible and
    // occludes until the end of the same send pass.
    let mut second = login(&mut w, 2);
    put(&mut w, 2, FAR);
    step(&mut w, &mut peer);
    assert!(matches!(
        second.try_recv().unwrap(),
        ServerMessage::World3d(_)
    ));
    assert!(second.is_empty());
    put(&mut w, 2, middle);
    second.close();
    step(&mut w, &mut peer);
    assert!(!greeting(&w, id));
    assert!(!w.players.contains_key(&2));
    step(&mut w, &mut peer);
    assert!(greeting(&w, id));
}

fn change(w: &mut VoxelWorld, car: VehicleId, change: Change) {
    let fleet = &mut w.frontier.fleet;
    fleet
        .replace(
            car,
            fleet.get(car).unwrap().revision,
            change,
            &w.terrain,
            &[],
        )
        .unwrap();
}

#[test]
fn cross_column_chassis_and_seat_are_unique_and_driver_wakes_without_greeting() {
    let (mut w, id, [one]) = room();
    put(&mut w, 1, NEAR);
    let pose = VehiclePose::new([-16.2, 15., -8.5], 0.).unwrap();
    let car = w
        .frontier
        .fleet
        .create(pose, &w.terrain, &[START, NEAR])
        .unwrap();
    let mut peers = [one, login(&mut w, 2)];
    put(&mut w, 2, [19., 15., -8.5]);
    step(&mut w, &mut peers);
    assert!(greeting(&w, id)); // eyes above the empty frame
    for slot in VehicleSlot::ALL {
        let v = w.frontier.fleet.get(car).unwrap();
        let mut assembly = v.assembly;
        assembly
            .install(v.service_context(), slot, slot.part())
            .unwrap();
        change(&mut w, car, Change::Service(assembly));
    }
    change(&mut w, car, Change::Board(2));
    // The driver stays at a distant pedestrian fixture position. Occupancy
    // and wake must both read the authoritative seat, even before C3 driving.
    let data = w.resident_local(id).unwrap();
    let local = data.local(&w.terrain);
    assert_eq!(local.vehicles, pose.occupancy(true).collect::<Vec<_>>());
    assert!(local.others.is_empty());
    assert_eq!(local.players.len(), 1);
    w.rejected_step(1);
    assert!(!greeting(&w, id));
    put(&mut w, 1, FAR);
    let before = facts(&w, id);
    w.rejected_step(2);
    assert!(!greeting(&w, id));
    assert_ne!(facts(&w, id).position, before.position);
    assert!(peers.iter().all(Peer::is_empty));
    put(&mut w, 2, pose.driver_feet());
    w.restart_inline_after_skip();
    step(&mut w, &mut peers);
    assert!(!greeting(&w, id));
    let data = w.resident_local(id).unwrap();
    let local = data.local(&w.terrain);
    assert!(local.players.is_empty() && local.others.is_empty());
    assert_eq!(local.vehicles.len(), 2);
}

fn edit(w: &mut VoxelWorld, target: [i32; 3], place: bool) {
    let p = &w.players[&1];
    let [x, y, z] = p.character.body.position;
    let dx = target[0] as f32 + 0.5 - x;
    let dz = target[2] as f32 + 0.5 - z;
    let dy = target[1] as f32 + if place { 1. } else { 0.5 } - y - EYE_HEIGHT;
    w.edit_block(
        1,
        BlockEdit {
            target,
            expected: w.terrain.get(target),
            place,
            yaw: dx.atan2(-dz).rem_euclid(std::f32::consts::TAU),
            pitch: dy.atan2(dx.hypot(dz)),
            slot: p.character.inventory.selected,
            inventory_revision: p.character.inventory.revision,
        },
    );
    assert!(
        w.players[&1].actions.container_error.is_empty(),
        "{}",
        w.players[&1].actions.container_error
    );
}

#[test]
fn building_and_removal_recheck_route_and_protect_both_contact_cells() {
    let (mut w, id, mut peer) = room();
    let bag = &mut w.players.get_mut(&1).unwrap().character.inventory;
    bag.selected = 7;
    bag.slots[7] = Some(InventoryEntry {
        item_id: w.registry.block_item_id(STONE).unwrap().into(),
        quantity: 1,
        instance: None,
    });
    put(&mut w, 1, [-14., 15., -7.5]);
    let [x, y, z] = facts(&w, id).end;
    edit(&mut w, [x, y - 1, z], true);
    assert_eq!(w.terrain.get([x, y, z]), STONE);
    for _ in 0..6 {
        step(&mut w, &mut peer);
        assert_eq!(facts(&w, id).position, START);
    }
    edit(&mut w, [x, y, z], false);
    assert_eq!(w.terrain.get([x, y, z]), AIR);
    for _ in 0..10 {
        step(&mut w, &mut peer);
    }
    let crossed = facts(&w, id);
    assert_eq!(
        survivors::patrol::standing_cells(crossed.position).count(),
        2
    );
    for [x, y, z] in [crossed.start, crossed.end] {
        assert!(w.check_frontier_edit([x, y - 1, z], AIR).is_err());
        assert!(w.check_frontier_edit([x, y, z], STONE).is_err());
    }
    for _ in 0..15 {
        step(&mut w, &mut peer);
    }
    assert!(!facts(&w, id).outbound);
    assert!(w.check_frontier_edit(crossed.start, STONE).is_ok());
    println!(
        "blocked_ticks=6 seam={:?} protected={:?} released={:?} arrived={:?}",
        crossed.position,
        [crossed.start, crossed.end],
        crossed.start,
        facts(&w, id).position
    );
}

#[test]
fn eye_wall_changes_both_sight_checks_immediately() {
    let (mut w, id, mut peer) = room();
    put(&mut w, 1, NEAR);
    for (block, expected) in [(AIR, true), (STONE, false), (AIR, true)] {
        w.terrain.set([-17, 16, -9], block);
        let data = w.resident_local(id).unwrap();
        let local = data.local(&w.terrain);
        let patrol = roster(&w).patrol(id).unwrap();
        let f = patrol.facts();
        let sight = Sight::new(
            local.grid,
            f.position,
            local.players,
            local.others,
            local.vehicles,
        )
        .unwrap();
        assert_eq!(patrol.can_interact(1, f.identity, &local), expected);
        assert_eq!(
            sight
                .target_distance(1, -std::f32::consts::FRAC_PI_2, 0.)
                .is_some(),
            expected
        );
        step(&mut w, &mut peer);
        assert_eq!(greeting(&w, id), expected);
    }
}
