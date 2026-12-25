//! Exercise actual registration, including the distinction between a saved
//! airborne body and a fresh, grounded fallback.
use super::*;

mod driver;

const A: [u8; 16] = [7; 16];
const B: [u8; 16] = [8; 16];
const HOME: [f32; 3] = [28.5, 7., 32.5];
const OTHER: [f32; 3] = [34.5, 7., 32.5];
const ABOVE: [f32; 3] = [28.5, 8.2, 32.5];

fn world(mode: GameMode) -> VoxelWorld {
    let mut w = VoxelWorld::fixture(12345);
    w.npcs.clear();
    w.mode = mode;
    w.spawn_sites = vec![HOME, OTHER];
    w
}

fn login(w: &mut VoxelWorld, id: u32, uuid: [u8; 16]) -> Result<mpsc::Receiver<ServerMessage>> {
    let (tx, rx) = mpsc::channel(512);
    w.register_profile(id, uuid, format!("profile-{}", uuid[0]), tx)?;
    Ok(rx)
}

fn reject(w: &mut VoxelWorld, id: u32, uuid: [u8; 16]) {
    let before = w.captured_players().unwrap();
    let frontier = w.frontier_snapshot().unwrap();
    let count = w.player_count();
    match login(w, id, uuid) {
        Err(err) => assert_eq!(err.to_string(), "no unoccupied spawn position"),
        Ok(_) => panic!(
            "unexpected login at {:?}",
            w.players[&id].character.body.position
        ),
    }
    assert_eq!(w.player_count(), count);
    assert!(!w.players.contains_key(&id));
    assert_eq!(w.captured_players().unwrap(), before);
    assert_eq!(w.frontier_snapshot().unwrap(), frontier);
}

fn assert_vertical_overlap(a: [f32; 3], b: [f32; 3]) {
    assert!(distance(a, b) > 1.);
    assert!(survivors::actor_bounds(a).overlaps(&survivors::actor_bounds(b)));
}

#[test]
fn saved_body_and_fresh_spawn_skip_a_jumping_player() {
    for mode in [GameMode::Survival, GameMode::Sandbox] {
        let mut w = world(mode);
        let _owner = login(&mut w, 1, A).unwrap();
        let _peer = login(&mut w, 2, B).unwrap();
        assert_eq!(w.players[&1].character.body.position, HOME);
        let bag = w.players[&1].character.inventory.clone();
        w.unregister_player(1);
        let body = &mut w.players.get_mut(&2).unwrap().character.body;
        body.position = ABOVE;
        body.grounded = false;
        body.velocity[1] = 1.;
        assert_vertical_overlap(HOME, ABOVE);
        let peer = w.players[&2].saved_data(B).unwrap();
        let _back = login(&mut w, 3, A).unwrap();
        assert_eq!(
            w.players[&3].character.body.position, OTHER,
            "{mode:?} rejoined inside jumper"
        );
        assert_eq!(w.players[&3].character.inventory, bag);
        w.unregister_player(3);
        let _fresh = login(&mut w, 4, [9; 16]).unwrap();
        assert_eq!(w.players[&4].character.body.position, OTHER);
        assert_eq!(w.players[&2].saved_data(B).unwrap(), peer);
        assert_eq!(w.spawn_position(4), Some(OTHER));
    }
}

#[test]
fn sleeping_zombie_across_column_blocks_saved_body_from_either_side() {
    for (saved, blocker) in [(HOME, [28.5, 8.2, 31.96]), (ABOVE, [28.5, 7., 31.96])] {
        let mut w = world(GameMode::Survival);
        let _owner = login(&mut w, 1, A).unwrap();
        let body = &mut w.players.get_mut(&1).unwrap().character.body;
        body.position = saved;
        body.grounded = false;
        body.velocity = [0., -2., 0.];
        w.unregister_player(1);
        let local = w.spawn_test_npc(1, blocker);
        w.spawn_test_npc(2, [55.5, 20., 55.5]);
        assert_eq!(w.player_count(), 0);
        assert_ne!(column_at(saved), column_at(blocker));
        assert_vertical_overlap(saved, blocker);
        assert!(!exa_simulation::overlaps_grid(saved, &w.terrain));
        let columns = w.terrain.columns();
        let visits = w.npcs.visits();
        let _back = login(&mut w, 2, A).unwrap();
        let p = &w.players[&2];
        assert_eq!(
            p.character.body.position, OTHER,
            "saved {saved:?}, zombie {blocker:?}"
        );
        assert!(p.character.body.grounded);
        assert_eq!(p.character.body.velocity, [0.; 3]);
        // One nearby zombie for the saved position and the first spawn.
        assert_eq!(w.npcs.visits() - visits, 2);
        assert_eq!(w.npcs.npc(local).body.position, blocker);
        assert_eq!(w.terrain.columns(), columns);
    }
}

#[test]
fn no_site_rejects_without_consuming_identity_then_restores_airborne_profile() {
    let mut w = world(GameMode::Survival);
    let _owner = login(&mut w, 1, A).unwrap();
    let _peer = login(&mut w, 2, B).unwrap();
    let p = w.players.get_mut(&1).unwrap();
    p.character.body.position = ABOVE;
    p.character.body.grounded = false;
    p.character.body.velocity = [0., -2., 0.];
    p.character.inventory.selected = 8;
    p.character.hp = 73;
    let saved = p.saved_data(A).unwrap();
    assert!(!saved.inventory.is_empty());
    w.unregister_player(1);
    w.players.get_mut(&2).unwrap().character.body.position = HOME;
    w.spawn_sites = vec![OTHER];
    let other = w.spawn_test_npc(3, [OTHER[0], OTHER[1] + 1.2, OTHER[2]]);
    assert_vertical_overlap(HOME, ABOVE);
    reject(&mut w, 3, A);
    reject(&mut w, 4, [9; 16]);
    assert_eq!(w.saved_players[&A], saved);
    w.unregister_player(2);
    let _back = login(&mut w, 5, A).unwrap();
    assert_eq!(w.players[&5].saved_data(A).unwrap(), saved);
    w.npcs.despawn(other);
    let _fresh = login(&mut w, 6, [9; 16]).unwrap();
    assert_eq!(w.players[&6].character.body.position, OTHER);
}

#[test]
fn strict_spacing_and_face_contact_are_independent_constraints() {
    let mut w = world(GameMode::Sandbox);
    let h = exa_simulation::HEIGHT;
    for (i, (dx, dy, expected)) in [
        (0.9, 0., OTHER),
        (1., 0., OTHER),
        (1.01, 0., HOME),
        (0., h - 0.01, OTHER),
        (0., h, HOME),
        (0.57, 1.2, OTHER),
        (0.59, 1.2, HOME),
    ]
    .into_iter()
    .enumerate()
    {
        let obstacle = [HOME[0] + dx, HOME[1] + dy, HOME[2]];
        let handle = w.spawn_test_npc(4, obstacle);
        let _fresh = login(&mut w, 1, [10 + i as u8; 16]).unwrap();
        assert_eq!(
            w.players[&1].character.body.position, expected,
            "{obstacle:?}"
        );
        w.unregister_player(1);
        w.npcs.despawn(handle);
    }
}

#[test]
fn walker_at_one_metre_still_blocks_but_inactive_bodies_do_not() {
    let mut w = world(GameMode::Sandbox);
    let _peer = login(&mut w, 1, B).unwrap();
    w.players.get_mut(&1).unwrap().character.body.position[0] += 1.;
    w.spawn_sites = vec![HOME];
    reject(&mut w, 2, A);
    w.players
        .get_mut(&1)
        .unwrap()
        .hurt(injury::Damage::OutOfWorld);
    let dead = w.spawn_test_npc(5, HOME);
    w.npcs.update(dead, |npc| npc.actor.hp = 0);
    let _fresh = login(&mut w, 3, A).unwrap();
    assert_eq!(w.players[&3].character.body.position, HOME);
}

#[test]
fn retired_login_has_no_body_and_succession_requires_clearance() {
    let mut w = world(GameMode::Survival);
    let _owner = login(&mut w, 1, A).unwrap();
    w.players
        .get_mut(&1)
        .unwrap()
        .hurt(injury::Damage::OutOfWorld);
    w.end_life(1);
    w.unregister_player(1);
    w.spawn_sites = vec![HOME];
    let zombie = w.spawn_test_npc(5, ABOVE);
    let _back = login(&mut w, 2, A).unwrap();
    assert!(w.awaiting_successor(2));
    w.new_character(2, 1);
    assert!(w.awaiting_successor(2));
    assert!(w.players[&2].character.inventory.is_empty());
    w.npcs.despawn(zombie);
    let _peer = login(&mut w, 3, B).unwrap();
    assert_eq!(w.players[&3].character.body.position, HOME);
    w.players
        .get_mut(&3)
        .unwrap()
        .hurt(injury::Damage::OutOfWorld);
    w.new_character(2, 1);
    assert_eq!(w.players[&2].character.life.generation, 2);
    assert_eq!(w.players[&2].character.body.position, HOME);
}

#[test]
fn sandbox_respawn_skips_jumper_and_preserves_bag() {
    let mut w = world(GameMode::Sandbox);
    let _owner = login(&mut w, 1, A).unwrap();
    let _peer = login(&mut w, 2, B).unwrap();
    let p = w.players.get_mut(&1).unwrap();
    p.character.inventory.selected = 3;
    p.character.inventory.slots[3] = Some(InventoryEntry {
        item_id: FIELD_SUPPLIES.into(),
        quantity: 2,
        instance: None,
    });
    let bag = p.character.inventory.clone();
    p.hurt(injury::Damage::OutOfWorld);
    let body = &mut w.players.get_mut(&2).unwrap().character.body;
    body.position = ABOVE;
    body.grounded = false;
    body.velocity[1] = 1.;
    w.tick();
    assert_vertical_overlap(HOME, w.players[&2].character.body.position);
    assert_eq!(w.players[&1].character.hp, 100);
    assert_eq!(w.players[&1].character.inventory, bag);
    assert_eq!(w.players[&1].character.body.position, OTHER);
}
