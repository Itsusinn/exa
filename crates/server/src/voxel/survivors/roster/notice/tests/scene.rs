use super::*;
use crate::voxel::VoxelWorld;
use exa_protocol::{frontier::notices::Notices, Actor3d, Body};
use tokio::sync::mpsc;

const CLINIC: u32 = 0x827e_c7f6;
const WEST: u32 = 0x837e_c7fc;

// Match C6a's player prefix and use the actual local NPC query. Both
// viewers are living pedestrians, without a private interaction session.
fn visible(world: &VoxelWorld, viewer: u32) -> Notices {
    let mut players: Vec<_> = world
        .players
        .iter()
        .map(|(&id, p)| Actor3d {
            id,
            kind: 0,
            position: p.character.body.position,
            yaw: p.character.yaw,
            hp: p.character.hp,
            max_hp: 100,
        })
        .collect();
    players.sort_by_key(|p| p.id);
    let position = world.players[&viewer].character.body.position;
    let actors = world.npcs.actors(position, &players);
    let scene = world.public_scene(viewer, &actors).unwrap();
    let roster = world.frontier.roster.as_ref().unwrap();
    let rows = scene
        .residents()
        .iter()
        .map(|row| roster.notice(world.clock, row, world.tick).unwrap())
        .collect();
    let notices = Notices::new(rows).unwrap();
    // Public projection only. No private snapshot is assembled here.
    notices
        .validate_for(&scene, position, world.clock.elapsed_ticks(), None)
        .unwrap();
    notices
}

#[test]
fn both_nearby_peers_share_public_scene_notices_even_after_the_holder_disconnects() {
    let mut world = VoxelWorld::new(SEED).unwrap();
    world.mode = GameMode::Survival;
    world.tick = 41;
    let (tx, _first) = mpsc::channel(4);
    world.register_profile(1, A, "One".into(), tx).unwrap();
    for home in [[-20, -10], [-20, -4]] {
        world.ensure_column(home).unwrap();
    }
    let (tx, _second) = mpsc::channel(4);
    world.register_profile(2, B, "Two".into(), tx).unwrap();
    for (id, x) in [(1, -280.), (2, -278.)] {
        world.players.get_mut(&id).unwrap().character.body = Body {
            position: [x, 38., -104.],
            grounded: true,
            ..Default::default()
        };
    }
    world.advance_calendar().unwrap();
    assert_eq!((world.tick, world.clock.elapsed_ticks()), (42, 1));
    let initial = visible(&world, 1);
    let posted = initial.rows();
    assert_eq!(
        posted.iter().map(|n| n.id).collect::<Vec<_>>(),
        [CLINIC, WEST]
    );
    assert!(posted.iter().all(|n| matches!(n.state, Posted { .. })));
    act(
        world.frontier.roster.as_mut().unwrap(),
        CLINIC,
        who(A),
        Action::Accept(1),
    );
    let before = world.frontier_snapshot().unwrap();
    let bags = [1, 2].map(|id| world.players[&id].character.inventory.clone());
    let holder = visible(&world, 1);
    let observer = visible(&world, 2);
    assert_eq!(holder, observer);
    let bytes = rmp_serde::to_vec(&holder).unwrap();
    assert_eq!(bytes, rmp_serde::to_vec(&observer).unwrap());
    assert_eq!(rmp_serde::from_slice::<Notices>(&bytes).unwrap(), holder);
    let claimed = holder.rows();
    assert!(matches!(claimed[0].state, Claimed { .. }));
    assert_eq!(claimed[1], posted[1]);
    assert_eq!(world.frontier_snapshot().unwrap(), before);
    assert_eq!(
        [1, 2].map(|id| world.players[&id].character.inventory.clone()),
        bags
    );
    world.unregister_player(1);
    assert!(!world.players.contains_key(&1));
    assert!(world.saved_players.contains_key(&A));
    assert_eq!(visible(&world, 2).rows(), claimed);
    assert_eq!(world.frontier_snapshot().unwrap(), before);
    let roster = world.frontier.roster.as_ref().unwrap();
    let page = roster
        .tracking_page(world.clock, A, who(A), None, None)
        .unwrap();
    assert_eq!(page.total, 1);
    claimed[0]
        .validate_for(
            &public(roster, CLINIC, world.tick),
            1,
            None,
            Some(&page.rows[0]),
        )
        .unwrap();
}
