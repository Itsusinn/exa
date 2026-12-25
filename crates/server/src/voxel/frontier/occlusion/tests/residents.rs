use super::*;
use crate::voxel::test_fixture::residents::{publish, walk};
const ANCHOR: [i32; 3] = [-24, 32, -152];

#[test]
fn sleeping_resident_then_live_patrol_blocks_only_the_current_lane() {
    let (mut w, _rx) = world(GameMode::Survival);
    let f = publish(&mut w, [-2, -10], FurnitureKind::Toolbox);
    let side = if f.start[0] == f.end[0] { 0 } else { 2 };
    let sign = if f.start[side] < ANCHOR[side] { -1 } else { 1 };
    let yaw = if side == 0 {
        -FRAC_PI_2 * sign as f32
    } else if sign == 1 {
        0.
    } else {
        std::f32::consts::PI
    };
    let lane = |w: &mut VoxelWorld, cell: [i32; 3]| {
        let mut feet = [cell[0] as f32 + 0.5, 32., cell[2] as f32 + 0.5];
        feet[side] += sign as f32;
        w.players.get_mut(&1).unwrap().character.body.position = feet;
        let mut target = cell;
        target[1] += 1;
        target[side] -= sign;
        assert_eq!(w.terrain.get(target), GRASS);
        assert_eq!(
            exa_simulation::equipment::gather_target(&w.terrain, feet, yaw, 0.),
            Some((target, GRASS))
        );
        target
    };
    for mut cell in [f.start, f.end] {
        cell[1] += 1;
        cell[side] -= sign;
        assert_eq!(w.terrain.get(cell), AIR);
        w.terrain.set(cell, GRASS);
    }
    // The first observation is before any active patrol step.
    for (cell, ticket) in [(f.start, 1), (f.end, 2)] {
        if cell == f.end {
            walk(&mut w, f, FEET);
        }
        let target = lane(&mut w, cell);
        let request = gather(&w, ticket, target, yaw);
        unchanged(&mut w, |w| w.needs_request(1, request));
        assert!(
            w.players[&1].actions.needs_reply.1 == "目标已变化、被遮挡或过远。",
            "Wrong blocked lane feedback"
        );
        assert_eq!(w.players[&1].actions.needs_reply.0, ticket);
        let command = edit(&w, target, false, yaw, 0.);
        unchanged(&mut w, |w| w.edit_block(1, command));
        assert!(
            w.players[&1].actions.container_error == BLOCKED,
            "Wrong obstruction response"
        );
        assert_eq!(w.terrain.get(target), GRASS);
    }
    let target = lane(&mut w, f.start);
    w.needs_request(1, gather(&w, 3, target, yaw));
    assert!(
        w.players[&1].actions.needs_reply.1 == "采得一份野果。",
        "Missing berry harvest confirmation"
    );
    w.edit_block(1, edit(&w, target, false, yaw, 0.));
    assert!(w.players[&1].actions.container_error.is_empty());
    assert_eq!(w.terrain.get(target), AIR);
    assert_eq!(w.players[&1].character.inventory.revision, 2);
}

#[test]
fn ordinary_players_and_zombies_are_not_added_to_the_interaction_view() {
    let (mut w, _rx) = world(GameMode::Sandbox);
    let target = [-1, 16, -4];
    w.terrain.set(target, STONE);
    let (tx, _peer) = mpsc::channel(64);
    w.register_at(2, tx, [-0.5, 15., -1.]).unwrap();
    w.npcs
        .spawn((Npc::zombie(1 << 31, [9; 16], [-0.5, 15., -2.]),));
    w.edit_block(1, edit(&w, target, false, 0., 0.));
    assert_eq!(w.terrain.get(target), AIR);
    assert_eq!(w.players[&1].character.inventory.revision, 1);
    assert!(w.players[&1].actions.container_error.is_empty());
}
