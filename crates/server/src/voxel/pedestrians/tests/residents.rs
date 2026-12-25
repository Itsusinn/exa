use super::*;
use survivors::{roster::External, FirstExploration};

fn room(w: &mut VoxelWorld) -> [f32; 3] {
    // C1c2b's negative-column room. Create a real patrol, never wake it.
    let mut staged = Grid::unknown();
    for y in (0..WORLD_HEIGHT).step_by(16) {
        assert!(staged.apply_chunk([-32, y, -32], &[AIR; 4096]));
    }
    for x in -32..-16 {
        for z in -32..-16 {
            staged.set([x, 31, z], PLANK);
            staged.set([x, 36, z], BASALT);
        }
    }
    let position = [-24, 32, -24];
    staged.set(
        position,
        FurnitureKind::Toolbox.block(FurnitureFacing::PosZ),
    );
    let anchor = ContainerSnapshot {
        position,
        revision: 0,
        items: vec![],
    };
    let plan = FirstExploration {
        mode: w.mode,
        seed: w.world_seed,
        column: [-2, -2],
        known: &w.terrain,
        staged: &staged,
        generated: std::slice::from_ref(&anchor),
        spawn: Some(START),
        zombie: None,
    };
    let site = plan.candidates()[0];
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
    w.towns = terrain::towns::Towns::new(w.world_seed, w.terrain.columns()).unwrap();
    site.position()
}

#[test]
fn sleeping_resident_stops_walker_and_scheduled_zombie_and_survives_reopen() {
    let (mut w, mut rx) = world(GameMode::Survival);
    let feet = room(&mut w);
    // Use a lane that cannot touch the toolbox, irrespective of the chosen site.
    let axis = if feet[2] == -23.5 { 2 } else { 0 };
    let mut start = feet;
    start[axis] -= 3.;
    let mut enemy = feet;
    enemy[axis] += 3.;
    w.players.get_mut(&1).unwrap().character.body.position = start;
    let h = w.spawn_test_npc(4, enemy);
    // The resident blocks sight. A swing draws the zombie toward the sound
    // without granting a visible target or bypassing the resident's body.
    w.players.get_mut(&1).unwrap().swing(w.tick);
    let input = if axis == 0 {
        right()
    } else {
        PlayerInput {
            forward: -1.,
            ..Default::default()
        }
    };
    for _ in 0..64 {
        tick(&mut w, &mut rx);
        let pos = w.npcs.npc(h).body.position;
        assert!(pos[axis] > feet[axis] && !w.frontier_occupied(pos));
    }
    assert!((w.npcs.npc(h).body.position[axis] - feet[axis] - 2. * RADIUS).abs() < 0.01);
    for _ in 0..23 {
        let body = move_once(&mut w, &mut rx, input);
        assert!(body.position[axis] < feet[axis]);
        assert!(!w.frontier_occupied(w.npcs.npc(h).body.position));
    }
    assert!((feet[axis] - w.players[&1].character.body.position[axis] - 2. * RADIUS).abs() < 0.01);
    eprintln!(
        "sleeping resident={feet:?} walker={:?} zombie={:?}",
        w.players[&1].character.body.position,
        w.npcs.npc(h).body.position
    );
    round_trip(&w);
}

#[test]
fn survival_spawn_cannot_land_inside_a_resident() {
    let (mut w, _rx) = world(GameMode::Survival);
    let feet = room(&mut w);
    let [x, _, z] = feet.map(|v| v.floor() as i32);
    w.terrain.set([x, 36, z], AIR);
    assert_eq!(terrain::standing_position(&w.terrain, x, z), Some(feet));
    w.spawn_sites = vec![feet];
    w.player_command(1, "/spawn");
    let p = &w.players[&1];
    assert_eq!(p.character.body.position, START);
    assert!(
        p.actions
            .command_log
            .last()
            .unwrap()
            .text
            .contains("没有可用的出生点"),
        "Missing unavailable spawn warning"
    );
}
