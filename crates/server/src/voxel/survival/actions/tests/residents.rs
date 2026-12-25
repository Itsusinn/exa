use super::*;
use survivors::{
    patrol::{Facts, Local},
    roster::External,
    FirstExploration,
};

const ANCHOR: [i32; 3] = [-24, 32, -152];

// Fixed column from frontier/occlusion/tests/residents, independent of the town
// generator. The resident is admitted and advanced by the real Roster.
fn publish(w: &mut VoxelWorld) -> Facts {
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
    staged.set(ANCHOR, FurnitureKind::Toolbox.block(FurnitureFacing::PosZ));
    let anchor = ContainerSnapshot {
        position: ANCHOR,
        revision: 0,
        items: vec![],
    };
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
    let key = plan.candidates()[0].identity();
    let roster = w.frontier.roster.as_mut().unwrap();
    roster
        .create(
            &plan,
            key,
            w.clock,
            External {
                other_entities: 0,
                taken: &|_, _| false,
                occupied: &|_| false,
            },
        )
        .unwrap();
    let facts = roster.patrol(key.network_id).unwrap().facts();
    w.terrain.blocks.extend(staged.blocks);
    w.containers.insert(ANCHOR, anchor);
    facts
}

fn walk(w: &mut VoxelWorld, facts: Facts) {
    w.players.get_mut(&1).unwrap().character.body.position = FEET;
    let id = facts.identity.network_id;
    for _ in 0..150 {
        w.advance_calendar().unwrap();
        let local = Local {
            grid: &w.terrain,
            players: &[(1, FEET)],
            others: &[],
            vehicles: &[],
        };
        let roster = w.frontier.roster.as_mut().unwrap();
        roster.step(id, w.tick, &local).unwrap();
        let current = roster.patrol(id).unwrap().facts();
        if !current.outbound {
            assert_eq!(current.position.map(|v| v.floor() as i32), facts.end);
            return;
        }
    }
    panic!("patrol never reached the second ray");
}

#[test]
fn sleeping_then_moving_resident_closes_only_the_current_lane() {
    let (mut w, _rx) = world();
    let facts = publish(&mut w);
    let side = if facts.start[0] == facts.end[0] { 0 } else { 2 };
    let yaw = if side == 0 { -FRAC_PI_2 } else { 0. };
    let input = PlayerInput {
        pickup: true,
        ..swing(yaw)
    };
    let lane = |cell: [i32; 3]| {
        let center = [cell[0] as f32 + 0.5, 32., cell[2] as f32 + 0.5];
        let mut feet = center;
        let mut at = center;
        feet[side] += 0.9;
        at[side] -= 0.9;
        (feet, at)
    };
    let (feet, at) = lane(facts.start);
    w.players.get_mut(&1).unwrap().character.body.position = feet;
    bag(&mut w, at, stone(4));
    drop_item(&mut w, at, tool());
    let enemy = zombie(&mut w, 9, at);
    // No patrol step since publication.
    w.action(1, input);
    assert_eq!(w.npcs.npc(enemy).actor.hp, 30);
    assert!(!markers(&w)[0].reachable);
    assert!(!w.collect_remains(1));
    assert_eq!(w.players[&1].character.inventory.revision, 0);
    assert_eq!(w.ground.items_for_test().clone().len(), 1);
    assert!(!w.survival_dirty);
    w.npcs.clear();
    walk(&mut w, facts);
    let (other_feet, other_at) = lane(facts.end);
    w.players.get_mut(&1).unwrap().character.body.position = other_feet;
    bag(&mut w, other_at, stone(7));
    let second = zombie(&mut w, 10, other_at);
    assert!(markers(&w).iter().all(|m| !m.reachable));
    w.action(1, input);
    assert_eq!(w.npcs.npc(second).actor.hp, 30);
    assert_eq!(w.players[&1].character.inventory.revision, 0);
    w.tick += 12;
    w.players.get_mut(&1).unwrap().character.body.position = feet;
    let first = zombie(&mut w, 9, at);
    let shown = markers(&w);
    assert!(shown.iter().any(|m| m.id == 1 && m.reachable));
    assert!(shown.iter().any(|m| m.id == 2 && !m.reachable));
    w.action(1, input);
    assert_eq!(w.npcs.npc(first).actor.hp, 20);
    assert_eq!(w.players[&1].character.inventory.slots[0], Some(stone(4)));
    w.action(1, pick());
    assert_eq!(w.players[&1].character.inventory.slots[1], Some(tool()));
    assert!(w.ground.items_for_test().is_empty());
}
