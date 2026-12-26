use super::*;
use crate::voxel::test_fixture::residents::{facts, publish};

#[test]
fn patrol_changes_which_close_lane_blocks_enemy_damage() {
    let mut w = world();
    w.mode = GameMode::Survival;
    w.ensure_new_roster().unwrap();
    let f = publish(&mut w, [-2, -10], FurnitureKind::Toolbox);
    let id = f.identity.network_id;
    let side = if f.start[0] == f.end[0] { 0 } else { 2 };
    let lane = |cell: [i32; 3]| {
        let mut from = [cell[0] as f32 + 0.5, 32., cell[2] as f32 + 0.5];
        let mut to = from;
        from[side] -= 0.75;
        to[side] += 0.75;
        (from, to)
    };
    let (origin, target) = lane(f.start);
    let h = w.spawn_test_npc(1, origin);
    // register_at keeps this unprofiled walker in local occupancy without
    // triggering a conversational greeting that would interrupt the patrol.
    let _rx = player(&mut w, 1, target);
    let blocked = |w: &mut VoxelWorld, (from, to)| {
        assert!(distance(from, to) < 1.65);
        assert!(clear_line_grid(chest(from), chest(to), &w.terrain));
        assert!(!w.frontier_occupied(from) && !w.frontier_occupied(to));
        w.npcs.update(h, |n| n.body.position = from);
        w.players.get_mut(&1).unwrap().character.body.position = to;
        pass(w);
        assert_eq!(w.players[&1].character.hp, 100);
        assert_eq!(w.npcs.npc(h).attack_tick, 0);
        assert_eq!(seen(w, h), None);
    };
    blocked(&mut w, lane(f.start));

    // Drive only the production resident scheduler between two NPC samples.
    for _ in 0..150 {
        w.advance_calendar().unwrap();
        w.step_residents();
        if !facts(&w, id).outbound {
            break;
        }
    }
    assert_eq!(facts(&w, id).position.map(|v| v.floor() as i32), f.end);
    blocked(&mut w, lane(f.end));
    w.npcs.update(h, |n| n.body.position = origin);
    w.players.get_mut(&1).unwrap().character.body.position = target;
    pass(&mut w);
    assert_eq!(w.players[&1].character.hp, 96);
    assert_eq!(w.npcs.npc(h).attack_tick, w.tick);
    assert_eq!(seen(&w, h), Some((1, target, w.tick)));
}
