use crate::voxel::{
    fleet::{Change, VehicleId},
    npcs::{
        chest,
        tests::{player, snapshot},
        Sighting, MEMORY_TICKS,
    },
    *,
};
use exa_simulation::{targeting::frontier::Obstacles, vehicle::VehiclePose};
use hecs::Entity;
use std::f32::consts::FRAC_PI_4;

mod drivers;
mod residents;

fn world() -> VoxelWorld {
    let mut w = VoxelWorld::fixture(12345);
    w.npcs.clear();
    w.tick = 29;
    w
}

fn park(w: &mut VoxelWorld, pose: VehiclePose) -> VehicleId {
    let actors: Vec<_> = w
        .players
        .values()
        .map(|p| p.character.body.position)
        .chain(
            w.npcs
                .nearby(pose.position(), 3.)
                .map(|(_, n)| n.body.position),
        )
        .collect();
    w.frontier.fleet.create(pose, &w.terrain, &actors).unwrap()
}

fn seen(w: &VoxelWorld, h: Entity) -> Option<(u32, [f32; 3], u64)> {
    w.npcs
        .world
        .get::<&Option<Sighting>>(h)
        .unwrap()
        .as_ref()
        .map(|s| (s.player, s.point, s.tick))
}

// Isolate the production pass for synthetic poses, including a seated player.
// Match tick's walking-occupant list and leave the full driver box to Fleet.
fn pass(w: &mut VoxelWorld) {
    w.advance_calendar().unwrap();
    let walkers: Vec<_> = w
        .players
        .iter()
        .filter(|&(&id, p)| p.character.hp > 0 && w.frontier.fleet.driven_by(id).is_none())
        .map(|(&id, p)| (id, p.character.body.position))
        .collect();
    w.step_npcs(&walkers);
}

#[test]
fn both_directions_touch_negative_seam_beyond_five_metres_but_ignore_rear_frame() {
    for sign in [-1., 1.] {
        let mut w = world();
        for x in [-32, -16] {
            for z in [-32, -16] {
                assert!(w.terrain.apply_chunk([x, 0, z], &[AIR; 4096]));
                for i in x..x + 16 {
                    for k in z..z + 16 {
                        w.terrain.set([i, 6, k], GRAVEL);
                    }
                }
            }
        }
        // Only the lower X column indexes the frame. The ray is exactly on
        // its max face. Even its nearer Z face is outside either 5 m view.
        let pose = VehiclePose::new([-16.7, 7., -16.], 0.).unwrap();
        assert_eq!(pose.bounds().max[0], -16.);
        let at = |offset: f32| [-16., 7., -16. + sign * offset];
        let (from, to) = (at(-6.375), at(6.375));
        let h = w.spawn_test_npc(1, from);
        let _rx = player(&mut w, 1, to);
        let id = park(&mut w, pose);
        assert!(clear_line_grid(chest(from), chest(to), &w.terrain));
        assert!(Obstacles::new(&[pose.bounds()], &[])
            .unwrap()
            .blocks_line(chest(from), chest(to)));
        pass(&mut w);
        assert_eq!(seen(&w, h), None);
        assert_eq!(w.npcs.npc(h).body.position[2], from[2]);

        w.frontier.fleet.recover(id, 1).unwrap();
        park(&mut w, VehiclePose::new(at(8.5), 0.).unwrap());
        pass(&mut w);
        assert_eq!(seen(&w, h), Some((1, to, 31)));
        assert!((w.npcs.npc(h).body.position[2] - from[2]) * sign > 0.);
    }
}

#[test]
fn rotated_corner_hides_close_target_without_refreshing_or_spending_attack() {
    let mut w = world();
    let pose = VehiclePose::new([35., 7., 35.], FRAC_PI_4).unwrap();
    let [x, y, z] = pose.bounds().min;
    let from = [x + 0.62, y, z - 0.4];
    let first = [from[0], y, z - 1.5];
    let hidden = [x - 0.4, y, z + 0.62];
    let h = w.spawn_test_npc(1, from);
    let mut rx = player(&mut w, 1, first);
    let id = park(&mut w, pose);
    w.tick = 28;
    w.tick();
    assert_eq!(snapshot(&mut rx).hp, 100);
    assert_eq!(seen(&w, h), Some((1, first, 29)));

    // Place at the other side of the corner. Both footprints fit, but the
    // diagonal chest segment cuts the reserved box while still in melee range.
    assert!(!w.frontier_occupied(hidden));
    w.players.get_mut(&1).unwrap().character.body.position = hidden;
    let origin = w.npcs.npc(h).body.position;
    assert!(distance(origin, hidden) < 1.65);
    assert!(clear_line_grid(chest(origin), chest(hidden), &w.terrain));
    assert!(Obstacles::new(&[pose.bounds()], &[])
        .unwrap()
        .blocks_line(chest(origin), chest(hidden)));
    w.tick();
    let blocked = snapshot(&mut rx);
    assert_eq!(blocked.body.position, hidden);
    assert_eq!(blocked.hp, 100);
    assert_eq!(w.npcs.npc(h).attack_tick, 0);
    assert_eq!(seen(&w, h), Some((1, first, 29)));
    assert!(blocked.actors[1].position[2] < origin[2]);

    w.frontier.fleet.recover(id, 1).unwrap();
    w.tick();
    assert_eq!(snapshot(&mut rx).hp, 96);
    assert_eq!(w.npcs.npc(h).attack_tick, 31);
    assert_eq!(seen(&w, h), Some((1, hidden, 31)));
    w.tick();
    assert_eq!(snapshot(&mut rx).hp, 96);
    assert_eq!(w.npcs.npc(h).attack_tick, 31);
}

#[test]
fn hidden_nearest_yields_to_visible_tie_in_id_order_on_both_clients() {
    let mut w = world();
    let start = [32.5, 7., 34.5];
    let far = [32.5, 7., 39.5];
    let h = w.spawn_test_npc(1, start);
    let mut a = player(&mut w, 1, [36.5, 7., 34.5]);
    let _c = player(&mut w, 3, [32.5, 7., 29.5]);
    let mut b = player(&mut w, 2, far);
    park(&mut w, VehiclePose::new([34.5, 7., 34.5], 0.).unwrap());
    w.tick();
    assert_eq!(seen(&w, h), Some((2, far, 30)));
    let actors = snapshot(&mut a).actors;
    assert_eq!(actors, snapshot(&mut b).actors);
    assert!(actors[3].position[2] > start[2]);
}

#[test]
fn pursuit_stops_at_frame_and_hidden_strafing_does_not_extend_memory() {
    let mut w = world();
    let origin = [32.5, 7., 34.5];
    let first = [36.5, 7., 34.5];
    let h = w.spawn_test_npc(1, origin);
    let _rx = player(&mut w, 1, first);
    pass(&mut w);
    assert_eq!(seen(&w, h), Some((1, first, 30)));
    let pose = VehiclePose::new([34.5, 7., 34.5], 0.).unwrap();
    let id = park(&mut w, pose);
    for elapsed in 1..=MEMORY_TICKS {
        let z = if elapsed.is_multiple_of(2) { 34. } else { 35. };
        w.players.get_mut(&1).unwrap().character.body.position[2] = z;
        pass(&mut w);
        let expected = (elapsed < MEMORY_TICKS).then_some((1, first, 30));
        assert_eq!(seen(&w, h), expected);
        let p = w.npcs.npc(h).body.position;
        assert!(p[0] + exa_simulation::RADIUS <= pose.bounds().min[0] + 0.01);
        assert!((p[2] - origin[2]).abs() < 0.01);
    }
    assert!(w.npcs.npc(h).body.position[0] > origin[0] + 0.5);
    assert_eq!(w.npcs.npc(h).attack_tick, 0);
    w.frontier.fleet.recover(id, 1).unwrap();
    pass(&mut w);
    assert_eq!(
        seen(&w, h),
        Some((1, w.players[&1].character.body.position, w.tick))
    );
}

#[test]
fn heard_swing_draws_investigation_while_frame_then_stone_hide_player() {
    let mut w = world();
    let from = [32.5, 7., 34.5];
    let to = [36.5, 7., 34.5];
    let h = w.spawn_test_npc(1, from);
    let _rx = player(&mut w, 1, to);
    let id = park(&mut w, VehiclePose::new([34.5, 7., 34.5], 0.).unwrap());
    w.players.get_mut(&1).unwrap().swing(w.tick);
    pass(&mut w);
    assert_eq!(seen(&w, h), None);
    assert!(w.npcs.npc(h).body.position[0] > from[0]);
    w.frontier.fleet.recover(id, 1).unwrap();
    w.terrain.set([34, 8, 34], STONE);
    pass(&mut w);
    assert_eq!(seen(&w, h), None);
    w.terrain.set([34, 8, 34], AIR);
    pass(&mut w);
    assert_eq!(seen(&w, h), Some((1, to, 32)));
}

#[test]
fn missing_survival_roster_denies_close_hit_until_restored() {
    let mut w = world();
    w.mode = GameMode::Survival;
    let h = w.spawn_test_npc(1, [32.5, 7., 34.5]);
    let to = [33.5, 7., 34.5];
    let _rx = player(&mut w, 1, to);
    w.advance_calendar().unwrap();
    let roster = w.frontier.roster.take().unwrap();
    w.step_npcs(&[(1, to)]);
    assert_eq!(seen(&w, h), None);
    assert_eq!(w.players[&1].character.hp, 100);
    assert_eq!(w.npcs.npc(h).attack_tick, 0);
    w.frontier.roster = Some(roster);
    pass(&mut w);
    assert_eq!(seen(&w, h), Some((1, to, 31)));
    assert_eq!(w.players[&1].character.hp, 96);
    assert_eq!(w.npcs.npc(h).attack_tick, 31);
}
