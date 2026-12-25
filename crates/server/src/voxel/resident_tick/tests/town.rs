use super::*;
use exa_model::relief::{Character, DELIVERY_TICKS};
use std::fs;
use survivors::roster::Action;

const CLINIC: u32 = 0x827e_c7f6;
const WEST: u32 = 0x837e_c7fc;
const EAST: u32 = 0x837f_07fb;
const GUARDS: [[f32; 3]; 2] = [[-308.5, 31., -52.5], [-253.5, 29., -74.5]];

fn explore(w: &mut VoxelWorld) -> [hecs::Entity; 2] {
    for home in [[-20, -10], [-20, -4], [-16, -5]] {
        assert!(!w.terrain.has_column(home));
        w.ensure_column(home).unwrap();
    }
    assert_eq!(roster(w).len(), 3);
    assert_eq!(w.npcs.len(), 5);
    println!(
        "published seed={} world={} calendar={} feet={:?} zombies={}",
        w.world_seed,
        w.tick,
        w.clock.elapsed_ticks(),
        [CLINIC, WEST, EAST].map(|id| facts(w, id).position),
        w.npcs.len()
    );
    assert!(w.take_survival_dirty());
    GUARDS.map(|position| {
        let (handle, n) = w.npcs.nearby(position, 0.).next().unwrap();
        assert_eq!(n.body.position, position);
        assert_eq!(n.actor.hp, 30);
        handle
    })
}

fn roof(w: &VoxelWorld, id: u32) -> [f32; 3] {
    let f = facts(w, id);
    let [x, _, z] = f.start;
    let p = terrain::standing_position(&w.terrain, x, z).unwrap();
    assert!((4.0..=32.).contains(&distance(p, f.position)));
    p
}

fn center([x, y, z]: [i32; 3]) -> [f32; 3] {
    [x as f32 + 0.5, y as f32, z as f32 + 0.5]
}

fn check_wait(w: &VoxelWorld, f: Facts) {
    assert!((30..60).contains(&f.wait_ticks));
    assert_eq!(
        (w.tick + u64::from(f.wait_ticks)) % 30,
        u64::from(f.identity.network_id) % 30
    );
}

#[test]
fn real_town_guarded_round_trips_actual_wait_and_visitors() {
    let mut w = VoxelWorld::new(SEED).unwrap();
    w.mode = GameMode::Survival;
    w.tick = 41; // the migrated world's calendar is deliberately younger
    let mut peer = [login(&mut w, 1)];
    let guards = explore(&mut w);
    let before = w.frontier_snapshot().unwrap().roster;
    for id in [CLINIC, WEST, EAST] {
        let start = facts(&w, id);
        let above = roof(&w, id);
        put(&mut w, 1, above);
        for remaining in (0..start.wait_ticks).rev() {
            step(&mut w, &mut peer);
            assert_eq!(facts(&w, id).wait_ticks, remaining);
            assert_eq!(facts(&w, id).position, start.position);
        }
        for returning in [false, true] {
            let target = center(if returning { start.start } else { start.end });
            for _ in 0..25 {
                let old = facts(&w, id);
                step(&mut w, &mut peer);
                let now = facts(&w, id);
                assert!(!greeting(&w, id));
                assert!(distance(now.position, target) < distance(old.position, target));
                assert!((distance(now.position, old.position) - 0.04).abs() < 0.004);
            }
            let arrived = facts(&w, id);
            assert!(distance(arrived.position, target) < 0.01);
            assert_eq!(arrived.outbound, returning);
            check_wait(&w, arrived);
            println!(
                "town {id:#x} tick={} returning={returning} arrived={arrived:?}",
                w.tick
            );
            if !returning {
                for remaining in (0..arrived.wait_ticks).rev() {
                    step(&mut w, &mut peer);
                    assert_eq!(facts(&w, id).wait_ticks, remaining);
                    assert_eq!(facts(&w, id).position, arrived.position);
                }
            }
        }
        // Enter the other endpoint briefly, with R4 tracking still enabled.
        let arrived = facts(&w, id);
        put(&mut w, 1, center(start.end));
        for _ in 0..3 {
            step(&mut w, &mut peer);
            assert!(greeting(&w, id));
            assert_eq!(facts(&w, id).wait_ticks, arrived.wait_ticks);
            assert_eq!(facts(&w, id).position, arrived.position);
        }
        put(&mut w, 1, above);
        step(&mut w, &mut peer);
        assert!(!greeting(&w, id));
        assert_eq!(facts(&w, id).wait_ticks, arrived.wait_ticks - 1);
        println!(
            "visitor {id:#x} greeted=3 wait={} departure_tick={} resumed_wait={}",
            arrived.wait_ticks,
            w.tick,
            facts(&w, id).wait_ticks
        );
        for (h, initial) in guards.into_iter().zip(GUARDS) {
            let n = w.npcs.npc(h);
            assert_eq!(n.actor.hp, 30);
            assert!(!w.frontier_occupied(n.body.position));
            println!(
                "after {id:#x} guard={:#x} initial={initial:?} now={:?} player_hp={}",
                n.actor.id, n.body.position, w.players[&1].character.hp
            );
        }
        assert!(!w.take_survival_dirty());
    }
    let after = w.frontier_snapshot().unwrap().roster;
    assert_eq!(after.scores, before.scores);
    for (old, new) in before.residents.into_iter().zip(after.residents) {
        assert_eq!(
            ResidentRecord {
                patrol: new.patrol,
                ..old
            },
            new
        );
    }
}

fn reopen(w: VoxelWorld, path: &Path) -> VoxelWorld {
    let snapshot = w.frontier_snapshot().unwrap();
    w.save(path).unwrap();
    let tick = w.tick;
    drop(w);
    let bytes = fs::read(path).unwrap();
    assert!(bytes.starts_with(b"DNG3D001"));
    let manifest: Save = rmp_serde::from_slice(&bytes[8..]).unwrap();
    assert_eq!(manifest.version, 29);
    let loaded = VoxelWorld::open_or_create(path, GameMode::Sandbox).unwrap();
    assert_eq!(loaded.mode, GameMode::Survival);
    assert_eq!(loaded.tick, tick);
    assert!(!greeting(&loaded, CLINIC));
    assert_eq!(loaded.frontier_snapshot().unwrap(), snapshot);
    println!("v29 tick={tick} restored={:?}", facts(&loaded, CLINIC));
    loaded
}

#[test]
fn real_town_v29_reload_during_greeting_then_wait_and_settle_sleeping_claim() {
    let root = Path::new(env!("CARGO_MANIFEST_DIR")).join("../../target/r7-c4p2-validation/worlds");
    fs::create_dir_all(&root).unwrap();
    let dir = tempfile::tempdir_in(root).unwrap();
    let path = dir.path().join("world3d.bin");
    let mut w = VoxelWorld::open_or_create(&path, GameMode::Survival).unwrap();
    let mut peer = [login(&mut w, 1)];
    explore(&mut w);
    let owner = Character::new([1; 16], 1).unwrap();
    let initial = w.frontier_snapshot().unwrap().roster;
    // Direct ledger operations isolate persistence from the future UI.
    let r = w.frontier.roster.as_mut().unwrap();
    for (id, action) in [
        (CLINIC, Action::Accept(1)),
        (CLINIC, Action::Deliver(1)),
        (WEST, Action::Accept(1)),
    ] {
        let panel = r.panel(w.clock, id, owner).unwrap();
        let change = r.prepare(w.clock, owner, panel, action).unwrap();
        r.commit(w.clock, owner, change).unwrap();
    }
    let claim = r.panel(w.clock, WEST, owner).unwrap();
    let expected = claim
        .ledger
        .advance(DELIVERY_TICKS, Some(claim.actor))
        .unwrap();
    let changed = w.frontier_snapshot().unwrap().roster;
    assert_ne!(initial.residents[0].stock, changed.residents[0].stock);
    assert!(changed.scores[0].valley_aid > 0);
    let above = roof(&w, CLINIC);
    put(&mut w, 1, above);
    let start = facts(&w, CLINIC);
    for _ in 0..start.wait_ticks + 8 {
        step(&mut w, &mut peer);
    }
    let middle = facts(&w, CLINIC);
    assert!((0.30..0.34).contains(&distance(middle.position, start.position)));
    put(&mut w, 1, center(start.end));
    step(&mut w, &mut peer);
    assert!(greeting(&w, CLINIC));
    assert_eq!(facts(&w, CLINIC).position, middle.position);
    println!("saving mid-walk tick={} greeting=true", w.tick);
    let mut w = reopen(w, &path);
    let mut peer = [login(&mut w, 1)];
    put(&mut w, 1, above);
    for _ in 0..17 {
        step(&mut w, &mut peer);
    }
    let arrived = facts(&w, CLINIC);
    assert!(!arrived.outbound);
    check_wait(&w, arrived);
    for _ in 0..7 {
        step(&mut w, &mut peer);
    }
    let mut w = reopen(w, &path);
    let mut peer = [login(&mut w, 1)];
    assert_eq!(facts(&w, CLINIC).wait_ticks, arrived.wait_ticks - 7);
    for _ in 0..arrived.wait_ticks - 7 {
        step(&mut w, &mut peer);
    }
    assert_eq!(facts(&w, CLINIC).position, arrived.position);
    step(&mut w, &mut peer);
    assert_ne!(facts(&w, CLINIC).position, arrived.position);
    println!(
        "v29 resumed tick={} position={:?} after_wait={}",
        w.tick,
        facts(&w, CLINIC).position,
        arrived.wait_ticks - 7
    );
    assert_eq!(roster(&w).pending(owner).collect::<Vec<_>>(), [WEST]);
    // Fast-forward the calendar only to the previous tick. Exercise the
    // actual deadline through tick while the claimant is far from WEST.
    while w.clock.elapsed_ticks() < DELIVERY_TICKS - 1 {
        w.advance_calendar().unwrap();
    }
    w.restart_inline_after_skip();
    assert_eq!(roster(&w).standing(owner), Some(claim.actor));
    step(&mut w, &mut peer);
    assert_eq!(w.clock.elapsed_ticks(), DELIVERY_TICKS);
    assert_eq!(facts(&w, WEST), initial.residents[1].patrol);
    assert_eq!(roster(&w).pending(owner).count(), 0);
    assert_eq!(roster(&w).standing(owner), expected.default);
    let summary = w.frontier_snapshot().unwrap().roster;
    let west = summary.residents[1];
    assert_eq!(west.stock, expected.after.fields().stock.fields());
    assert_eq!(west.phase, expected.after.fields().phase);
    assert_eq!(west.revision, claim.revision + 1);
    assert_eq!(summary.residents[0].revision, changed.residents[0].revision);
    println!(
        "calendar={} clinic_stock={:?}->{:?} scores={:?}->{:?} west_revision={}->{} phase={:?}",
        summary.as_of,
        initial.residents[0].stock,
        changed.residents[0].stock,
        changed.scores,
        summary.scores,
        claim.revision,
        west.revision,
        west.phase
    );
}
