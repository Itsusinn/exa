//! The three sites are pinned by the B3a/B3b seed-12345 town walks.
//! Observe the published world directly. No candidate replay for the oracle.
use super::super::{slot, zombie_uuid, ZombieCandidate};
use crate::{
    entity_data::{EntityData, MAX_ENTITIES},
    voxel::{
        survivors::{
            actor_bounds,
            roster::{Action, Roster, Snapshot},
            FirstExploration, Identity,
        },
        *,
    },
};
use exa_model::{
    community::{Faction, Stock},
    relief::{Character, Phase, Relief},
};
use std::fs;

mod conflicts;
mod persistence;

const SEED: u64 = 12345;
const CLINIC: [i32; 2] = [-20, -10];
const WEST: [i32; 2] = [-20, -4];
const EAST: [i32; 2] = [-16, -5];
const HOMES: [[i32; 2]; 3] = [CLINIC, WEST, EAST];
const ANCHORS: [[i32; 3]; 3] = [[-310, 26, -151], [-307, 31, -55], [-256, 29, -77]];
const FEET: [[f32; 3]; 3] = [
    [-308.5, 26., -153.5],
    [-306.5, 31., -52.5],
    [-253.5, 29., -77.5],
];
const GUARD: [f32; 3] = [-308.5, 31., -52.5];

fn world() -> VoxelWorld {
    let mut w = VoxelWorld::new(SEED).unwrap();
    w.mode = GameMode::Survival;
    w
}

fn snapshot(w: &VoxelWorld) -> Snapshot {
    w.frontier_snapshot().unwrap().roster
}

fn entities(w: &VoxelWorld) -> Vec<EntityData> {
    let mut records = w.captured_entities().unwrap();
    records.sort_by_key(|n| n.network_id);
    records
}

fn login(w: &mut VoxelWorld, uuid: [u8; 16]) {
    let (tx, _rx) = mpsc::channel(128);
    w.register_profile(1, uuid, "Walker".into(), tx).unwrap();
}

fn guard(column: [i32; 2], position: [f32; 3]) -> ZombieCandidate {
    let network_id = slot(column);
    ZombieCandidate {
        network_id,
        uuid: zombie_uuid(SEED, network_id),
        position,
    }
}

fn assert_guard(w: &VoxelWorld, expected: ZombieCandidate) {
    let (_, n) = w
        .npcs
        .nearby(expected.position, 0.)
        .find(|(_, n)| n.actor.id == expected.network_id)
        .unwrap();
    assert_eq!(n.uuid, expected.uuid);
    assert_eq!(n.actor.position, expected.position);
    assert_eq!(n.body.position, expected.position);
    assert_eq!(n.actor.hp, 30);
    println!("R4 {expected:?} hp={}", n.actor.hp);
}

fn assert_town(w: &VoxelWorld, created: u64) {
    let facts = snapshot(w);
    assert_eq!(facts.as_of, created);
    assert_eq!(facts.residents.len(), 3);
    println!(
        "seed={} world_tick={} active={} residents={:?}",
        w.world_seed, w.tick, facts.as_of, facts.residents
    );
    for (i, resident) in facts.residents.iter().enumerate() {
        let faction = if i == 0 {
            Faction::ValleyAid
        } else {
            Faction::RoadCrew
        };
        let identity = Identity::for_home(SEED, HOMES[i], faction).unwrap();
        assert_eq!(
            identity.network_id,
            [0x827e_c7f6, 0x837e_c7fc, 0x837f_07fb][i]
        );
        assert_eq!(resident.patrol.identity, identity);
        assert_eq!(resident.patrol.position, FEET[i]);
        assert_eq!(resident.patrol.start, FEET[i].map(|v| v.floor() as i32));
        assert_eq!(
            resident.patrol.end,
            [[-309, 26, -153], [-306, 31, -53], [-254, 29, -77]][i]
        );
        assert_eq!(resident.faction_id, faction as u8);
        assert_eq!(resident.revision, 1);
        assert_eq!(
            (resident.created_at, resident.tick, resident.serial),
            (created, created, 1)
        );
        let initial = Relief::new(Stock::new(faction), created).unwrap().fields();
        assert_eq!(resident.stock, initial.stock.fields());
        assert_eq!(resident.phase, initial.phase);
        assert!(
            matches!(resident.phase, Phase::Active(r) if r.opened_at == created && r.claim.is_none())
        );
        assert_eq!(w.containers[&ANCHORS[i]].revision, 0);
        assert!(w.frontier_occupied(FEET[i]));
        assert!(!w
            .npcs
            .nearby(FEET[i], 2.)
            .any(|(_, n)| actor_bounds(FEET[i]).overlaps(&actor_bounds(n.body.position))));
    }
    assert_eq!(w.npcs.len(), 5);
    assert_guard(w, guard(WEST, GUARD));
    assert_guard(w, guard(EAST, [-253.5, 29., -74.5]));
}

#[test]
fn real_town_preview_stream_reverse_and_repeat_preserve_both_factions_and_r4() {
    let mut forward = world();
    let mut reverse = world();
    for w in [&mut forward, &mut reverse] {
        // Distinguish active calendar time from an older world's larger tick.
        w.tick = 40;
        for _ in 0..17 {
            w.advance_calendar().unwrap();
        }
        assert_eq!(w.clock.elapsed_ticks(), 17);
        let before = w.frontier_snapshot().unwrap();
        let towns = serde_json::to_value(w.towns.snapshot().archive(SEED)).unwrap();
        let actors = entities(w);
        let boxes = w.containers.clone();
        let grid = w.terrain.clone();
        for c in HOMES {
            assert!(!w.terrain.has_column(c));
            let preview = terrain::preview(SEED, c, &w.towns).unwrap();
            assert_eq!(preview.len(), 8 * 4096);
        }
        assert_eq!(
            serde_json::to_value(w.towns.snapshot().archive(SEED)).unwrap(),
            towns
        );
        assert_eq!(w.terrain, grid);
        assert_eq!(w.containers, boxes);
        assert_eq!(entities(w), actors);
        assert_eq!(w.frontier_snapshot().unwrap(), before);
        assert!(!w.take_survival_dirty());
    }
    for c in HOMES {
        forward.ensure_column(c).unwrap();
        assert!(forward.take_survival_dirty());
    }
    for c in HOMES.into_iter().rev() {
        reverse.warm_region(c);
        assert!(reverse.try_column(c).unwrap());
        assert!(reverse.take_survival_dirty());
    }
    assert_eq!(forward.terrain, reverse.terrain);
    assert_eq!(forward.containers, reverse.containers);
    assert_eq!(snapshot(&forward), snapshot(&reverse));
    for w in [&mut forward, &mut reverse] {
        assert_town(w, 17);
        let actors = entities(w);
        let boxes = w.containers.clone();
        let residents = snapshot(w);
        for c in HOMES {
            w.ensure_column(c).unwrap();
            assert!(w.try_column(c).unwrap());
        }
        assert_eq!(entities(w), actors);
        assert_eq!(w.containers, boxes);
        assert_eq!(snapshot(w), residents);
        assert!(!w.take_survival_dirty());
    }
}

#[test]
fn sandbox_bootstrap_invalid_spawn_and_protected_columns_never_backfill() {
    let mut w = VoxelWorld::new(SEED).unwrap();
    w.ensure_column(WEST).unwrap();
    assert_guard(&w, guard(WEST, GUARD));
    assert!(w.frontier.roster.is_none());
    w.mode = GameMode::Survival;
    let spawn = std::mem::take(&mut w.spawn_sites);
    w.ensure_column(EAST).unwrap();
    assert_eq!(w.npcs.len(), 4);
    w.spawn_sites = vec![[f32::NAN, 26., 0.]];
    w.ensure_column(CLINIC).unwrap();
    w.spawn_sites = spawn;
    w.ensure_new_roster().unwrap();
    for c in HOMES {
        assert!(w.try_column(c).unwrap());
    }
    assert!(snapshot(&w).residents.is_empty());
    assert_eq!(w.npcs.len(), 4);
    assert!(!w.take_survival_dirty());

    let mut w = world();
    w.spawn_sites[0] = FEET[1];
    w.ensure_column(WEST).unwrap();
    assert!(snapshot(&w).residents.is_empty());
    assert_eq!(w.npcs.len(), 3);
    assert!(w.containers.contains_key(&ANCHORS[1]));
    assert!(!w.take_survival_dirty());
}
