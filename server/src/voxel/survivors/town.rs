//! Audit untouched authority output. No hand-painted terrain or inventory.
use super::*;
use crate::voxel::{
    population::zombie_candidate,
    town_layout::{BuildingUse, TownLayout, TownLot},
    VoxelWorld,
};
use exa_protocol::{Body, PlayerInput, GRAVEL};
use exa_simulation::{clear_line_grid, distance, step_in_grid, EYE_HEIGHT};
use std::collections::{BTreeMap, BTreeSet, VecDeque};

const SEED: u64 = 12345;
const REGION: [i32; 2] = [-2, -1];

fn town() -> TownLayout {
    // Read the pinned layout from the same in-memory snapshot used at save.
    let mut world = VoxelWorld::new(SEED).unwrap();
    world.mode = GameMode::Survival;
    world.ensure_column([-16, -5]).unwrap();
    let mut archive = serde_json::to_value(world.towns.snapshot().archive(SEED)).unwrap();
    let starts: Vec<([i32; 2], TownLayout)> =
        serde_json::from_value(archive["starts"].take()).unwrap();
    starts.into_iter().find(|(r, _)| *r == REGION).unwrap().1
}

fn explore(columns: impl Iterator<Item = [i32; 2]>) -> (VoxelWorld, BTreeMap<u32, Candidate>) {
    let mut world = VoxelWorld::new(SEED).unwrap();
    world.mode = GameMode::Survival;
    let spawn = world.spawn_sites[0];
    let mut sites = BTreeMap::new();
    for column in columns {
        let known = world.terrain.clone();
        assert!(unexplored(&known, column));
        world.ensure_column(column).unwrap();
        // Immediately isolate the eight newly published sections and their
        // anchors, before any player, edit or tick. Production will pass
        // these directly from commit_column before publication.
        let mut staged = Grid::unknown();
        let [x, z] = column.map(|v| v * CHUNK_EDGE);
        for y in (0..WORLD_HEIGHT).step_by(16) {
            let origin = [x, y, z];
            staged
                .blocks
                .insert(origin, world.terrain.blocks[&origin].clone());
        }
        let anchors: Vec<_> = world
            .containers
            .values()
            .filter(|a| column_at(feet(a.position)) == column)
            .cloned()
            .collect();
        let zombie = zombie_candidate(SEED, column, &staged, &anchors, spawn);
        if let Some(guard) = zombie {
            assert!(world
                .npcs
                .nearby(guard.position, 0.)
                .any(|(_, n)| n.actor.id == guard.network_id
                    && n.uuid == guard.uuid
                    && n.body.position == guard.position));
        }
        let plan = FirstExploration {
            mode: world.mode(),
            seed: SEED,
            column,
            known: &known,
            staged: &staged,
            generated: &anchors,
            spawn: Some(spawn),
            zombie: zombie.map(|g| g.position),
        };
        let selected = plan.candidates();
        let mut empty = anchors.clone();
        empty.reverse();
        for a in &mut empty {
            a.items.clear();
        }
        assert_eq!(
            selected,
            FirstExploration {
                generated: &empty,
                ..plan
            }
            .candidates()
        );
        assert!(FirstExploration {
            known: &world.terrain,
            ..plan
        }
        .candidates()
        .is_empty());
        for site in selected {
            assert!(site.can_commit(
                SEED,
                &known,
                |n, u| !world.npcs.accepts(n, u)
                    || anchors
                        .iter()
                        .flat_map(|a| &a.items)
                        .filter_map(|i| i.instance)
                        .any(|i| i.uuid == u),
                |area| world
                    .npcs
                    .nearby(site.position(), 4.)
                    .any(|(_, n)| area.overlaps(&actor_bounds(n.body.position)))
            ));
            assert!(sites.insert(site.identity().network_id, site).is_none());
        }
    }
    (world, sites)
}

fn yaw(from: Position, to: Position) -> f32 {
    (to[0] - from[0]).atan2(from[2] - to[2])
}

fn advance(grid: &Grid, actors: &[Position], mut body: Body, to: Position) -> Option<Body> {
    if overlaps_grid(to, grid)
        || actors
            .iter()
            .any(|&p| actor_bounds(p).overlaps(&actor_bounds(to)))
    {
        return None;
    }
    for _ in 0..20 {
        if distance(body.position, to) < 0.1 && body.grounded {
            return Some(body);
        }
        let input = PlayerInput {
            forward: 1.,
            yaw: yaw(body.position, to),
            ..Default::default()
        };
        step_in_grid(&mut body, input, grid, actors);
    }
    None
}

fn approach(world: &VoxelWorld, lot: &TownLot, site: &Candidate, actors: &[Position]) -> Position {
    let grid = &world.terrain;
    let [x, h, z] = lot.street;
    assert_eq!(grid.get(lot.street), GRAVEL);
    let y = h + 1;
    let [dx, dz] = [(lot.origin[0] - x) / 7, (lot.origin[2] - z) / 7];
    let start = feet([x, y, z]);
    let mut body = Body {
        position: start,
        grounded: true,
        ..Default::default()
    };
    assert!(!overlaps_grid(start, grid));
    for i in 1..=3 {
        let target = [x + dx * i, y, z + dz * i];
        body = advance(grid, actors, body, feet(target)).expect("street to threshold");
    }
    let [a, _, b] = lot.entrance;
    assert_eq!([a, b], [x + 3 * dx, z + 3 * dz]);
    // Walk from the actual doorway, retaining the 30 Hz motion state
    // along each path. All guards and prospective residents are obstacles.
    let mut queue = VecDeque::from([([a, b], body)]);
    let mut reached = BTreeSet::from([[a, b]]);
    let eye = |[x, y, z]: Position| [x, y + EYE_HEIGHT, z];
    let mut player = None;
    let mut storage = false;
    while let Some(([a, b], body)) = queue.pop_front() {
        let p = body.position;
        storage |= container_reachable(grid, p, site.anchor());
        if player.is_none()
            && distance(p, site.position()) <= 1.5
            && clear_line_grid(eye(p), eye(site.position()), grid)
        {
            player = Some(p);
        }
        for q @ [i, j] in [[a + 1, b], [a - 1, b], [a, b + 1], [a, b - 1]] {
            if reached.contains(&q) || !(0..2).all(|k| (lot.min[k]..=lot.max[k]).contains(&q[k])) {
                continue;
            }
            if let Some(next) = advance(grid, actors, body, feet([i, y, j])) {
                reached.insert(q);
                queue.push_back((q, next));
            }
        }
    }
    assert!(storage, "storage blocked at {:?}", site.anchor());
    player.unwrap_or_else(|| panic!("cannot reach {site:?} from {start:?}"))
}

#[test]
fn default_town_from_street_to_both_factions() {
    let layout = town();
    let lots: Vec<_> = layout
        .lots
        .iter()
        .filter(|l| matches!(l.usage, BuildingUse::Clinic | BuildingUse::Warehouse))
        .collect();
    let mut columns = BTreeSet::new();
    for lot in &lots {
        let [min, max] = [lot.min, lot.max].map(|p| p.map(|v| v.div_euclid(CHUNK_EDGE)));
        for x in min[0]..=max[0] {
            for z in min[1]..=max[1] {
                columns.insert([x, z]);
            }
        }
        assert!(layout.roads.contains(&lot.street));
        columns.insert(column_at(feet(lot.street)));
    }
    let (world, sites) = explore(columns.iter().copied());
    assert_eq!(sites, explore(columns.iter().rev().copied()).1);
    let mut found = BTreeSet::new();
    let mut shared_with_guard = false;
    for site in sites.values() {
        let [x, _, z] = site.anchor();
        let lot = lots
            .iter()
            .find(|lot| {
                (lot.min[0]..=lot.max[0]).contains(&x) && (lot.min[1]..=lot.max[1]).contains(&z)
            })
            .unwrap();
        let faction = site.identity().faction;
        assert!(matches!(
            (faction, lot.usage),
            (Faction::ValleyAid, BuildingUse::Clinic) | (Faction::RoadCrew, BuildingUse::Warehouse)
        ));
        let guards: Vec<_> = world
            .npcs
            .nearby(site.position(), 16.)
            .map(|(_, n)| n.body.position)
            .collect();
        shared_with_guard |= guards.iter().any(|&p| column_at(p) == site.identity().home);
        let mut actors = guards.clone();
        actors.extend(
            sites
                .values()
                .filter(|other| *other != site)
                .map(Candidate::position),
        );
        let resident = Body {
            position: site.position(),
            grounded: true,
            ..Default::default()
        };
        // Each of the three cardinal exits must permit a real one-cell
        // walk with all other initial bodies still present.
        for &exit in &site.room[1..=3] {
            assert!(advance(&world.terrain, &actors, resident, feet(exit)).is_some());
        }
        actors.push(site.position());
        let player = approach(&world, lot, site, &actors);
        let [sx, sy, sz] = lot.street;
        println!("seed={SEED} region={REGION:?} {faction:?} {:?} site={:?} id={:#010x} uuid={} anchor={:?} street_feet={:?} threshold_floor={:?} player={player:?} yaw_rad={} guards={guards:?}",
            lot.usage,site.position(),site.identity().network_id,uuid::Uuid::from_bytes(site.identity().uuid),
            site.anchor(),feet([sx,sy+1,sz]),lot.entrance,yaw(player,site.position()));
        found.insert(faction as u8);
    }
    assert_eq!(found.len(), 2, "lots={lots:?} sites={sites:?}");
    assert!(shared_with_guard);
}
