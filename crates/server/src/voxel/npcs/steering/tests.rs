use super::*;
use crate::voxel::navigation::Failure;

const START: Feet = [4.5, 10., 4.5];
const EAST: Feet = [8.5, 10., 4.5];

fn visible(token: &Arc<()>, point: Feet) -> Intent {
    Intent::Visible {
        player: 1,
        token: token.clone(),
        point,
        pursuit: Pursuit::Approach,
    }
}

#[test]
fn continuous_wait_tracks_current_goal_and_expires_only_after_the_outer_period() {
    let grid = Grid::unknown();
    let npc = Npc::zombie(1, [0; 16], START);
    let token = Arc::new(());
    let mut steering = Steering::default();
    let mut check = |tick, intent, since| {
        assert_eq!(steering.prepare(&npc, &intent, &grid, tick).forward, 0.);
        assert_eq!(steering.waiting(), since);
    };
    check(1, visible(&token, EAST), Some(1));
    check(7, visible(&token, [9., 10., 4.5]), Some(1));
    check(13, visible(&token, [9.5, 10., 4.5]), Some(1));
    let point = [10.25, 10., 4.5];
    check(14, visible(&token, point), Some(14));
    let investigate = |point| Intent::Investigate {
        token: token.clone(),
        point,
    };
    check(15, investigate(point), Some(14));
    check(16, visible(&token, point), Some(14));
    check(17, investigate([10.26, 10., 4.5]), Some(17));
    check(18, investigate(point), Some(18));
    check(19, visible(&token, [10.26, 10., 4.5]), Some(19));
    check(26, visible(&token, [10.26, 10., 4.5]), Some(26));
    check(27, visible(&Arc::new(()), [10.26, 10., 4.5]), Some(27));
    check(28, Intent::Idle, None);
}

#[test]
fn same_tick_admission_uses_wait_age_then_network_id_even_for_zero_work() {
    let grid = Grid::unknown();
    let mut npcs = Npcs::default();
    let intent = visible(&Arc::new(()), EAST);
    let mut moves = Vec::new();
    let mut requests = Vec::new();
    for id in 1..=6 {
        let handle = npcs.spawn((Npc::zombie(id, [id as u8; 16], START),));
        let (npc, steering) = npcs
            .world
            .query_one_mut::<(&Npc, &mut Steering)>(handle)
            .unwrap();
        if id == 6 {
            steering.prepare(npc, &intent, &grid, 4);
        }
        let input = steering.prepare(npc, &intent, &grid, 10);
        requests.push((steering.waiting().unwrap(), moves.len()));
        moves.push((id, handle, input));
    }
    requests.reverse();
    npcs.plan(requests, &mut moves, &grid, 10);
    assert_eq!(npcs.routes.requests, 4);
    assert_eq!(npcs.routes.expanded, 0);
    assert_eq!(npcs.routes.deferred, 2);
    assert_eq!(npcs.routes.failures[Failure::InvalidEndpoint as usize], 4);
    for (id, handle, input) in moves {
        let steering = npcs.world.get::<&Steering>(handle).unwrap();
        let deferred = matches!(id, 4 | 5);
        assert_eq!(steering.waiting(), deferred.then_some(10));
        assert_eq!(steering.searched, !deferred);
        assert_eq!(input.forward, 0.);
    }
}

#[test]
fn sixth_stall_yields_by_id_then_requests_once_before_trying_direct_again() {
    let mut grid = Grid::empty();
    for x in 4..=9 {
        grid.set([x, 9, 4], STONE);
    }
    let intent = visible(&Arc::new(()), EAST);
    for (id, delay) in [(7, 8), (13, 14)] {
        let npc = Npc::zombie(id, [0; 16], START);
        let mut steering = Steering::default();
        for tick in 0..6 {
            assert_eq!(steering.prepare(&npc, &intent, &grid, tick).forward, 0.32);
        }
        let retry = 6 + delay;
        for tick in 6..retry {
            assert_eq!(steering.prepare(&npc, &intent, &grid, tick).forward, 0.);
            assert_eq!(steering.waiting(), None);
        }
        assert_eq!(steering.prepare(&npc, &intent, &grid, retry).forward, 0.);
        assert_eq!(steering.waiting(), Some(retry));
        assert_eq!(
            steering.prepare(&npc, &intent, &grid, retry + 1).forward,
            0.32
        );
        assert_eq!(steering.waiting(), None);
    }
}

#[test]
fn same_tick_second_search_needs_all_384_remaining_expansions() {
    for (first, expected) in [(96, 480), (97, 97)] {
        // Each isolated platform faces an unreachable point across its west edge.
        let mut grid = Grid::empty();
        for (left, width, depth) in [(4, 8, 12), (24, 20, 20)] {
            for x in left..left + width {
                for z in 4..4 + depth {
                    grid.set([x, 9, z], STONE);
                }
            }
        }
        if first == 97 {
            grid.set([12, 9, 4], STONE);
        }
        let mut npcs = Npcs::default();
        let mut moves = Vec::new();
        for (id, x) in [(1, 4.5), (2, 24.5)] {
            let handle = npcs.spawn((Npc::zombie(id, [id as u8; 16], [x, 10., 4.5]),));
            let (npc, steering) = npcs
                .world
                .query_one_mut::<(&Npc, &mut Steering)>(handle)
                .unwrap();
            let intent = visible(&Arc::new(()), [x - 2., 10., 4.5]);
            let input = steering.prepare(npc, &intent, &grid, 10);
            assert_eq!(steering.waiting(), Some(10));
            moves.push((id, handle, input));
        }
        npcs.plan(vec![(10, 0), (10, 1)], &mut moves, &grid, 10);
        assert_eq!(npcs.routes.expanded, expected);
        assert_eq!(npcs.routes.failures[Failure::NoRoute as usize], 1);
        assert_eq!(
            npcs.routes.failures[Failure::Exhausted as usize],
            usize::from(first == 96)
        );
        let second = npcs.world.get::<&Steering>(moves[1].1).unwrap();
        assert_eq!(second.waiting(), (first == 97).then_some(10));
    }
}
