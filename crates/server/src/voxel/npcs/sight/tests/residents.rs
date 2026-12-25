use super::*;
use survivors::{patrol::Facts, roster::External, FirstExploration};

fn publish(w: &mut VoxelWorld) -> Facts {
    // A staged, previously unknown house, with one genuine patrol.
    let mut staged = Grid::unknown();
    for y in (0..WORLD_HEIGHT).step_by(CHUNK_EDGE as usize) {
        assert!(staged.apply_chunk([-32, y, -160], &[AIR; 4096]));
    }
    for x in -32..-16 {
        for z in -160..-144 {
            staged.set([x, 31, z], PLANK);
            staged.set([x, 36, z], BASALT);
        }
    }
    let anchor = ContainerSnapshot {
        position: [-24, 32, -152],
        revision: 0,
        items: vec![],
    };
    staged.set(
        anchor.position,
        FurnitureKind::Toolbox.block(FurnitureFacing::PosZ),
    );
    let plan = FirstExploration {
        mode: w.mode,
        seed: w.world_seed,
        column: [-2, -10],
        known: &w.terrain,
        staged: &staged,
        generated: std::slice::from_ref(&anchor),
        spawn: w.spawn_sites.first().copied(),
        zombie: None,
    };
    let identity = plan.candidates()[0].identity();
    let roster = w.frontier.roster.as_mut().unwrap();
    roster
        .create(
            &plan,
            identity,
            w.clock,
            External {
                other_entities: 0,
                taken: &|_, _| false,
                occupied: &|_| false,
            },
        )
        .unwrap();
    let facts = roster.patrol(identity.network_id).unwrap().facts();
    w.terrain.blocks.extend(staged.blocks);
    w.containers.insert(anchor.position, anchor);
    facts
}

#[test]
fn patrol_changes_which_close_lane_blocks_enemy_damage() {
    let mut w = world();
    w.mode = GameMode::Survival;
    w.ensure_new_roster().unwrap();
    let f = publish(&mut w);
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
    let current = |w: &VoxelWorld| {
        w.frontier
            .roster
            .as_ref()
            .unwrap()
            .patrol(id)
            .unwrap()
            .facts()
    };
    for _ in 0..150 {
        w.advance_calendar().unwrap();
        w.step_residents();
        if !current(&w).outbound {
            break;
        }
    }
    assert_eq!(current(&w).position.map(|v| v.floor() as i32), f.end);
    blocked(&mut w, lane(f.end));
    w.npcs.update(h, |n| n.body.position = origin);
    w.players.get_mut(&1).unwrap().character.body.position = target;
    pass(&mut w);
    assert_eq!(w.players[&1].character.hp, 96);
    assert_eq!(w.npcs.npc(h).attack_tick, w.tick);
    assert_eq!(seen(&w, h), Some((1, target, w.tick)));
}
