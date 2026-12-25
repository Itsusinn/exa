use super::*;
use exa_model::relief::{Character, Phase, DELIVERY_TICKS};
use survivors::{
    roster::{Action, External},
    FirstExploration, Identity,
};

// Stage a complete unseen room with a real generated anchor. Keep it away
// from the spawn and streaming radius, with no other actors or equipment.
fn resident(w: &mut VoxelWorld, x: i32, kind: FurnitureKind) -> Identity {
    let mut staged = Grid::unknown();
    let column = [x, -10];
    let [x, z] = column.map(|n| n * CHUNK_EDGE);
    for y in (0..WORLD_HEIGHT).step_by(16) {
        assert!(staged.apply_chunk([x, y, z], &[AIR; 4096]));
    }
    for i in x..x + 16 {
        for j in z..z + 16 {
            staged.set([i, 31, j], PLANK);
            staged.set([i, 36, j], BASALT);
        }
    }
    let position = [x + 8, 32, z + 8];
    staged.set(position, kind.block(FurnitureFacing::PosZ));
    let anchor = ContainerSnapshot {
        position,
        revision: 0,
        items: vec![],
    };
    let plan = FirstExploration {
        mode: w.mode,
        seed: w.world_seed,
        column,
        known: &w.terrain,
        staged: &staged,
        generated: std::slice::from_ref(&anchor),
        spawn: w.spawn_sites.first().copied(),
        zombie: None,
    };
    let key = plan.candidates()[0].identity();
    w.frontier
        .roster
        .as_mut()
        .unwrap()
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
    w.terrain.blocks.extend(staged.blocks);
    w.containers.insert(position, anchor);
    key
}

fn accept(w: &mut VoxelWorld, key: Identity) {
    let actor = Character::new(A, 1).unwrap();
    let roster = w.frontier.roster.as_mut().unwrap();
    let panel = roster.panel(w.clock, key.network_id, actor).unwrap();
    let candidate = roster
        .prepare(w.clock, actor, panel, Action::Accept(1))
        .unwrap();
    roster.commit(w.clock, actor, candidate).unwrap();
}

#[test]
fn exact_deadline_and_pending_claim_default_once_even_after_retry_and_succession() {
    for advance_first in [true, false] {
        let mut w = world();
        let _a = login(&mut w, 1, A);
        let _b = login(&mut w, 2, B);
        let due = resident(&mut w, -3, FurnitureKind::MedicalCabinet);
        let open = resident(&mut w, -1, FurnitureKind::Toolbox);
        accept(&mut w, due);
        w.advance_calendar().unwrap();
        accept(&mut w, open);
        let owner = Character::new(A, 1).unwrap();
        let id = car(&mut w, PARK, 0.);
        board(&mut w, id, 1);
        while w.clock.elapsed_ticks() < DELIVERY_TICKS - 1 {
            w.clock.advance_tick();
            w.tick += 1;
        }
        // Real tick order, then a direct retirement with time still due.
        if advance_first {
            w.advance_calendar().unwrap();
        } else {
            w.clock.advance_tick();
            w.tick += 1;
        }
        assert_eq!(
            w.frontier.roster.as_ref().unwrap().pending(owner).count(),
            if advance_first { 1 } else { 2 }
        );
        lethal(&mut w);
        w.end_life(1);
        let dead = w.frontier_snapshot().unwrap();
        let score = dead.roster.scores[0];
        assert_eq!(
            (
                score.uuid,
                score.generation,
                score.valley_aid,
                score.road_crew
            ),
            (A, 1, -1, -1)
        );
        assert_eq!(dead.roster.as_of, DELIVERY_TICKS);
        assert_eq!(
            w.frontier.roster.as_ref().unwrap().pending(owner).count(),
            0
        );
        assert!(dead
            .roster
            .residents
            .iter()
            .all(|r| matches!(r.phase, Phase::Waiting { .. })));
        assert!(w.frontier.fleet.driven_by(1).is_none());
        w.end_life(1);
        w.new_character(1, 2);
        w.unregister_player(1);
        let _again = login(&mut w, 3, A);
        assert_eq!(w.frontier_snapshot().unwrap(), dead);
        w.new_character(3, 1);
        w.advance_calendar().unwrap();
        let next = w.frontier_snapshot().unwrap();
        assert_eq!(next.fleet, dead.fleet);
        assert_eq!(next.roster.residents, dead.roster.residents);
        assert_eq!(next.roster.scores[1], dead.roster.scores[1]);
        let score = next.roster.scores[0];
        assert_eq!(
            (score.generation, score.valley_aid, score.road_crew),
            (2, 0, 0)
        );
        assert_eq!(w.survival.last_id, 1);
    }
}

#[test]
fn current_successor_and_needs_override_old_offline_copy() {
    let mut w = world();
    let _first = login(&mut w, 7, A);
    w.unregister_player(7);
    let _again = login(&mut w, 1, A);
    lethal(&mut w);
    w.end_life(1);
    w.new_character(1, 1);
    let id = car(&mut w, PARK, 0.);
    board(&mut w, id, 1);
    let p = w.players.get_mut(&1).unwrap();
    assert_eq!(p.character.life.generation, 2);
    assert_eq!(w.survival.lives[&A].generation, 1);
    // Fast-forward this body's needs alone to its first dehydration hit.
    for _ in 0..91_799 {
        assert_eq!(p.character.needs.tick(true), 0);
    }
    assert_eq!(p.character.needs.tick(true), 2);
    let needs = p.character.needs;
    p.character.hp = 2;
    p.hurt(needs.damage_source());
    assert_eq!(p.character.death_cause, Some(DeathCause::Dehydration));
    w.end_life(1);
    assert!(w.awaiting_successor(1));
    assert!(w.frontier.fleet.driven_by(1).is_none());
    w.unregister_player(1);
    assert_eq!(w.survival.last_id, 2);
    assert_eq!(w.survival.lives[&A].generation, 2);
    assert_eq!(w.survival.bodies[&A].restore().0, needs);
    let dir = scratch();
    let mut reopened = save_reopen(&w, &dir.path().join("current.bin"));
    let _new = login(&mut reopened, 8, A);
    assert!(reopened.awaiting_successor(8));
    assert_eq!(reopened.players[&8].character.needs, needs);
    assert_eq!(
        reopened.players[&8].character.death_cause,
        Some(DeathCause::Dehydration)
    );
    reopened.new_character(8, 2);
    assert_eq!(reopened.players[&8].character.life.generation, 3);
}
