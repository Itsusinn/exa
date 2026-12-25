use super::*;
use exa_model::vehicle::VehicleSlot;

fn change(w: &mut VoxelWorld, id: VehicleId, change: Change) {
    let fleet = &mut w.frontier.fleet;
    let revision = fleet.get(id).unwrap().revision;
    fleet
        .replace(id, revision, change, &w.terrain, &[])
        .unwrap();
}

fn seated() -> (VoxelWorld, VehicleId, mpsc::Receiver<ServerMessage>) {
    let mut w = world();
    let pose = VehiclePose::new([34.75, 7., 34.5], 0.).unwrap();
    let id = park(&mut w, pose);
    for slot in VehicleSlot::ALL {
        let v = w.frontier.fleet.get(id).unwrap();
        let mut assembly = v.assembly;
        assembly
            .install(v.service_context(), slot, slot.part())
            .unwrap();
        change(&mut w, id, Change::Service(assembly));
    }
    // Exercise actual authority binding with a directly placed seated body.
    // Do not run the pedestrian input phase for this fixture.
    let rx = player(&mut w, 1, pose.driver_feet());
    change(&mut w, id, Change::Board(1));
    assert_eq!(w.frontier.fleet.driven_by(1).unwrap().id, id);
    (w, id, rx)
}

#[test]
fn bound_targets_chassis_stops_low_hit_but_exposed_chest_takes_high_hit() {
    let (mut w, id, _rx) = seated();
    let pose = w.frontier.fleet.get(id).unwrap().state.pose;
    let target = pose.driver_feet();
    let low = [33.5, 7., 34.5];
    let high = [33.5, 8., 34.5];
    let h = w.spawn_test_npc(1, low);
    assert!(clear_line_grid(chest(low), chest(target), &w.terrain));
    pass(&mut w);
    assert_eq!(seen(&w, h), None);
    assert_eq!(w.players[&1].character.hp, 100);
    assert_eq!(w.npcs.npc(h).attack_tick, 0);

    // Move the attacker onto an adjacent full block, outside the chassis.
    w.terrain.set([33, 7, 34], STONE);
    w.npcs.update(h, |n| n.body.position = high);
    assert!(distance(high, target) < 1.65);
    assert!(clear_line_grid(chest(high), chest(target), &w.terrain));
    let occupied: Vec<_> = pose.occupancy(true).collect();
    assert!(Obstacles::new(&occupied, &[])
        .unwrap()
        .blocks_line(chest(high), chest(target)));
    pass(&mut w);
    assert_eq!(seen(&w, h), Some((1, target, 31)));
    assert_eq!(w.players[&1].character.hp, 96);
    assert_eq!(w.npcs.npc(h).attack_tick, 31);
}

#[test]
fn earlier_lethal_hit_skips_fatal_target_but_other_driver_box_blocks_until_leave() {
    let (mut w, id, _rx) = seated();
    let pose = w.frontier.fleet.get(id).unwrap().state.pose;
    let from = [34.75, 8., 30.5];
    let to = [34.75, 8., 38.5];
    for p in [[33, 7, 34], [34, 7, 30], [34, 7, 38]] {
        w.terrain.set(p, STONE);
    }
    let killer = w.spawn_test_npc(0, [33.5, 8., 34.5]);
    let h = w.spawn_test_npc(1, from);
    let _peer = player(&mut w, 2, to);
    w.players.get_mut(&1).unwrap().character.hp = 4;
    assert!(clear_line_grid(chest(from), chest(to), &w.terrain));
    for occupied in [false, true] {
        let boxes: Vec<_> = pose.occupancy(occupied).collect();
        assert_eq!(
            Obstacles::new(&boxes, &[])
                .unwrap()
                .blocks_line(chest(from), chest(to)),
            occupied
        );
    }

    // The earlier NPC kills the driver in this very pass. The later observer
    // must skip that player, but Fleet still owns the seat until dismount.
    pass(&mut w);
    assert_eq!(w.players[&1].character.hp, 0);
    assert_eq!(w.npcs.npc(killer).attack_tick, 30);
    assert_eq!(seen(&w, h), None);
    assert_eq!(w.npcs.npc(h).attack_tick, 0);
    change(&mut w, id, Change::Leave(1));
    pass(&mut w);
    assert_eq!(seen(&w, h), Some((2, to, 31)));
    assert_eq!(w.players[&2].character.hp, 100);
}
