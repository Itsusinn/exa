use super::*;
use crate::voxel::VoxelWorld;
use std::time::Instant;

#[test]
fn road_survey() {
    for seed in [12345, 17, 200, 9, 314, 91827] {
        let start = Instant::now();
        let w = VoxelWorld::new(seed).unwrap();
        let roads = &w.towns.roads;
        let spawn = w.spawn_sites[0];
        let p = roads.patch([0, 0]).unwrap();
        let catalog = structures::catalog().unwrap();
        let kind = |p: Xz| {
            let sites = catalog.road_sites(seed, p.map(|v| v.div_euclid(REGION)));
            if let Some(site) = sites.iter().find(|s| s.center == p) {
                if site.exits.len() == 1 {
                    "C"
                } else {
                    "V"
                }
            } else if p.iter().all(|v| (0..64).contains(v)) {
                "G"
            } else {
                "T"
            }
        };
        let linked = roads
            .guide
            .is_some_and(|[x, _, z]| p.roads.keys().any(|pair| pair.contains(&[x, z])));
        assert_eq!(linked, !matches!(seed, 12345 | 314));
        println!("seed={seed} spawn={spawn:?} init={:?}", start.elapsed());
        for (&[a, b], r) in &p.roads {
            if kind(a) != "G" && kind(b) != "G" {
                continue;
            }
            let other = if kind(a) == "G" { b } else { a };
            let onward = roads.patch(other.map(|v| v.div_euclid(16))).unwrap();
            let next: Vec<_> = onward
                .roads
                .iter()
                .filter(|(p, _)| p.contains(&other) && **p != [a, b])
                .map(|([a, b], r)| (kind(*a), a, kind(*b), b, r.centerline.len()))
                .collect();
            println!(
                " {}{a:?} -> {}{b:?} length={} bridges={} next={next:?}",
                kind(a),
                kind(b),
                r.centerline.len(),
                r.centerline.iter().filter(|s| s.center.bridge).count()
            );
        }
    }
}

use exa_simulation::{grid::Grid, overlaps_grid, step_player_with_mobility, Mobility};
type Point = [i32; 3];
fn walk(map: &Grid, body: &mut Body, point: Point, mobility: Mobility) -> Option<u32> {
    let [x, y, z] = point;
    let h = (y + 1) as f32
        + if road_step(map.get([x, y + 1, z])) {
            0.5
        } else {
            0.
        };
    for n in 0..45 {
        let dx = x as f32 + 0.5 - body.position[0];
        let dz = z as f32 + 0.5 - body.position[2];
        let d = dx.hypot(dz);
        if d < 0.09 && body.grounded && (body.position[1] - h).abs() < 0.04 {
            return Some(n);
        }
        step_player_with_mobility(
            body,
            PlayerInput {
                forward: if d > 0.08 { 1. } else { 0. },
                yaw: dx.atan2(-dz),
                ..Default::default()
            },
            false,
            map,
            &[],
            mobility,
        );
    }
    None
}

fn test_route(seed: u64, village: Xz, guide: Xz, town: Option<Xz>) {
    let mut w = VoxelWorld::new(seed).unwrap();
    let spawn = w.spawn_sites[0];
    let patch = w.towns.roads.patch([0, 0]).unwrap();
    let a = &patch.roads[&[village.min(guide), village.max(guide)]];
    let mut path: Vec<_> = a.centerline.iter().map(|s| s.center.pos).collect();
    if village < guide {
        path.reverse()
    }
    let mut next = Vec::new();
    if let Some(town) = town {
        let more = w
            .towns
            .roads
            .patch(village.map(|v| v.div_euclid(16)))
            .unwrap();
        let b = &more.roads[&[village.min(town), village.max(town)]];
        next.extend(b.centerline.iter().map(|s| s.center.pos));
        if town < village {
            next.reverse()
        }
    }
    println!(
        "seed {seed}, {spawn:?} -> {:?} -> {:?} -> {:?} -> {:?}",
        path.first(),
        path.last(),
        next.first(),
        next.last()
    );
    for &[x, _, z] in path.iter().chain(&next) {
        w.ensure_column([x.div_euclid(16), z.div_euclid(16)])
            .unwrap();
    }
    let [vx, vz] = village;
    if town.is_some() {
        for x in (vx - 20).div_euclid(16)..=(vx + 20).div_euclid(16) {
            for z in (vz - 20).div_euclid(16)..=(vz + 20).div_euclid(16) {
                w.ensure_column([x, z]).unwrap();
            }
        }
    }
    if seed == 200 {
        assert_eq!(a.centerline.iter().filter(|s| s.center.bridge).count(), 12);
        for x in 28..40 {
            for z in 24..=26 {
                assert_eq!(w.terrain.get([x, 26, z]), PLANK);
                assert_eq!(w.terrain.get([x, 27, z]), AIR);
            }
        }
        assert_eq!(w.terrain.get([31, 25, 25]), WOOD);
        assert_eq!(w.terrain.get([32, 24, 25]), WATER);
        if let Ok(key) = std::env::var("EXA_ROAD_FIXTURE") {
            assert!(!key.is_empty() && key.bytes().all(|b| b.is_ascii_digit()));
            let dir = std::path::Path::new(env!("CARGO_MANIFEST_DIR"))
                .join(format!("../../target/r3e-{key}"));
            std::fs::create_dir(&dir).unwrap();
            // Geometry-only GPU fixture: keep enemies out of the scripted lane.
            w.npcs.clear();
            w.save(&dir.join("world3d.bin")).unwrap();
        }
    }
    let first = path[0];
    let [sx, sy, sz] = spawn.map(|v| v.floor() as i32);
    let mut entry = vec![[sx, sy - 1, sz]];
    let mut line = |to: Point| {
        let [mut x, y, mut z] = *entry.last().unwrap();
        while x != to[0] || z != to[2] {
            if x != to[0] {
                x += (to[0] - x).signum()
            } else {
                z += (to[2] - z).signum()
            }
            entry.push([x, y, z]);
        }
    };
    line([guide[0], sy - 1, guide[1]]);
    line(first);
    entry.pop();
    entry.append(&mut path);
    let mut path = entry;
    let first_gate = path.len();
    if town.is_some() {
        let [_, y, _] = *path.last().unwrap();
        for z in (vz + 3..vz + 20).rev() {
            path.push([vx, y, z]);
        }
        for x in (vx - 3..vx).rev() {
            path.push([x, y, vz + 3]);
        }
        for z in (vz..vz + 3).rev() {
            path.push([vx - 3, y, z]);
        }
        for x in (vx - 19..vx - 3).rev() {
            path.push([x, y, vz]);
        }
        path.extend(next);
    }
    let mut wounds = [Wound::default(); 6];
    wounds[4].damage = 100;
    wounds[5].damage = 100;
    let hurt = Mobility::from_wounds(&wounds);
    assert_eq!(hurt.walk_percent(), 40);
    let map = &w.terrain;
    for m in [Mobility::default(), hurt] {
        let mut body = Body {
            position: spawn,
            grounded: true,
            ..Default::default()
        };
        let mut ticks = 0;
        for (i, &point) in path.iter().chain(path.iter().rev()).enumerate() {
            if i == first_gate {
                println!("first gate distance={} ticks={ticks}", i - 1);
            }
            if i == path.len() {
                println!("one-way cells={} ticks={ticks}", path.len());
            }
            ticks += walk(map, &mut body, point, m)
                .unwrap_or_else(|| panic!("blocked {body:?} -> {point:?}"));
            assert!(!overlaps_grid(body.position, map));
        }
        println!("walk={} ticks={ticks}", m.walk_percent());
    }
}
#[test]
fn road_town_trips() {
    test_route(9, [91, 292], [28, 32], None);
    test_route(91827, [279, 92], [28, 32], None);
}
#[test]
fn road_village_trip() {
    test_route(17, [-200, 8], [28, 32], Some([-291, 103]));
}
#[test]
fn road_bridge_trip() {
    test_route(200, [72, 40], [25, 31], None);
}

fn directory() -> tempfile::TempDir {
    let base = std::path::Path::new(env!("CARGO_MANIFEST_DIR")).join("../../target/r3e");
    std::fs::create_dir_all(&base).unwrap();
    tempfile::tempdir_in(base).unwrap()
}

#[test]
fn v25_frozen_roads_preserve_started_town_and_back_up_every_archive() {
    use crate::voxel::Save;
    use std::fs;
    let dir = directory();
    let path = dir.path().join("world3d.bin");
    let mut w = VoxelWorld::new(12345).unwrap();
    let tool = [-256, 29, -77];
    let c = [-16, -5];
    w.ensure_column(c).unwrap();
    let pinned = w.towns.start(c).unwrap().1;
    w.containers.get_mut(&tool).unwrap().items.clear();
    let edit = [-254, 40, -77];
    w.terrain.set(edit, BASALT);
    assert!(w
        .terrain
        .blocks
        .values()
        .all(|section| section.iter().all(|&b| b < ROAD_STEP)));
    w.save(&path).unwrap();
    let mut bytes = fs::read(&path).unwrap();
    let mut save: Save = rmp_serde::from_slice(&bytes[8..]).unwrap();
    crate::voxel::regions::v7_fixture(&path, &save);
    save.version = 25;
    save.frontier = None;
    assert!(save.survival.is_none());
    let plans = save.towns.as_mut().unwrap();
    plans.roads = None;
    // The exact five-field town record in v25, with no trailing nil.
    assert_eq!(rmp_serde::to_vec(plans).unwrap()[0], 0x95);
    bytes.truncate(8);
    bytes.extend(rmp_serde::to_vec(&save).unwrap());
    fs::write(&path, &bytes).unwrap();
    let mut originals = Vec::new();
    for ext in ["chunks", "entities", "players", "industry"] {
        for entry in fs::read_dir(path.with_extension(ext)).unwrap() {
            let entry = entry.unwrap();
            originals.push((
                path.with_extension(format!("v25.bak.{ext}"))
                    .join(entry.file_name()),
                fs::read(entry.path()).unwrap(),
            ));
        }
    }
    let mut old = VoxelWorld::load(&path).unwrap();
    assert_eq!(old.terrain, w.terrain);
    assert_eq!(old.towns.roads.protected.as_ref(), &w.terrain.columns());
    assert_eq!(*old.towns.start(c).unwrap().1, *pinned);
    // This edge normally joins the partially explored town. Do not
    // build a truncated stub on the far side of its protected endpoint.
    let pair = [[-300, -104], [-286, -293]];
    assert!(w
        .towns
        .roads
        .patch([-19, -11])
        .unwrap()
        .roads
        .contains_key(&pair));
    assert!(!old
        .towns
        .roads
        .patch([-19, -11])
        .unwrap()
        .roads
        .contains_key(&pair));
    old.ensure_column([-19, -11]).unwrap();
    old.save(&path).unwrap();
    assert_eq!(fs::read(path.with_extension("v25.bak")).unwrap(), bytes);
    for (copy, data) in originals {
        assert_eq!(fs::read(copy).unwrap(), data)
    }
    let restored = VoxelWorld::load(&path).unwrap();
    assert_eq!(restored.towns.roads.rules(), RoadRules::IndependentGuide);
    assert_eq!(restored.towns.roads.protected, old.towns.roads.protected);
    assert_eq!(restored.terrain.get(edit), BASALT);
    assert!(restored.containers[&tool].items.is_empty());
    let good = fs::read(&path).unwrap();
    for i in 0..4 {
        let mut save: Save = rmp_serde::from_slice(&good[8..]).unwrap();
        let plan = &mut save.towns.as_mut().unwrap().roads;
        match i {
            0 => *plan = None,
            1 => plan.as_mut().unwrap().rules += 1,
            2 => plan.as_mut().unwrap().digest ^= 1,
            _ => {
                crate::voxel::regions::v7_fixture(&path, &save);
                save.version = 25;
                save.frontier = None;
            }
        }
        let mut bad = good[..8].to_vec();
        bad.extend(rmp_serde::to_vec(&save).unwrap());
        fs::write(&path, &bad).unwrap();
        assert!(VoxelWorld::open_or_create(&path, GameMode::Sandbox).is_err());
        assert_eq!(fs::read(&path).unwrap(), bad);
    }
}

// Both fixture seeds have no guide road under either rule. Switch the
// untouched spawn manifest before exploring any disputed connections.
fn v26_spawn(world: &VoxelWorld, path: &std::path::Path, rules: RoadRules) -> VoxelWorld {
    use crate::voxel::Save;
    use std::fs;
    world.save(path).unwrap();
    let mut bytes = fs::read(path).unwrap();
    let mut save: Save = rmp_serde::from_slice(&bytes[8..]).unwrap();
    assert_eq!(save.version, crate::voxel::regions::WORLD_VERSION);
    assert!(save.survival.is_none());
    crate::voxel::regions::v7_fixture(path, &save);
    save.version = 26;
    save.frontier = None;
    save.towns.as_mut().unwrap().roads.as_mut().unwrap().rules = rules as u32;
    bytes.truncate(8);
    bytes.extend(rmp_serde::to_vec(&save).unwrap());
    fs::write(path, &bytes).unwrap();
    let loaded = VoxelWorld::load(path).unwrap();
    assert_eq!(fs::read(path.with_extension("v26.bak")).unwrap(), bytes);
    loaded
}

#[test]
fn road_guide_does_not_displace_settlements_and_v26_pins_both_rules() {
    use crate::voxel::terrain;
    let dir = directory();
    let pair = [[-281, 97], [-87, 281]];
    let first = [-15, 7];
    let fresh = VoxelWorld::new(46).unwrap();
    assert_eq!(fresh.towns.roads.rules(), RoadRules::IndependentGuide);
    let route = fresh.towns.roads.patch(first).unwrap().roads[&pair].clone();
    let columns = BTreeSet::from_iter(
        route
            .footprint()
            .iter()
            .map(|t| [t.pos[0].div_euclid(16), t.pos[2].div_euclid(16)]),
    );
    let points: Vec<_> = route.centerline.iter().map(|t| t.center.pos).collect();
    assert_eq!((columns.len(), points.len()), (13, 201));
    for rules in [RoadRules::Legacy, RoadRules::IndependentGuide] {
        let path = dir.path().join(format!("world-{}.bin", rules as u32));
        let mut w = v26_spawn(&fresh, &path, rules);
        assert_eq!(w.towns.roads.rules(), rules);
        let preview: BTreeMap<_, _> = columns
            .iter()
            .map(|&c| (c, terrain::preview(46, c, &w.towns).unwrap()))
            .collect();
        for &c in columns.iter().take(6) {
            w.ensure_column(c).unwrap();
        }
        w.save(&path).unwrap();
        let mut reopened = VoxelWorld::load(&path).unwrap();
        assert_eq!(reopened.towns.roads.rules(), rules);
        assert_eq!(reopened.terrain, w.terrain);
        for &c in columns.iter().rev() {
            let patch = reopened.towns.roads.patch(c).unwrap();
            if rules == RoadRules::Legacy {
                assert!(!patch.roads.contains_key(&pair));
            } else {
                assert_eq!(patch.roads[&pair], route);
            }
            assert_eq!(
                terrain::preview(46, c, &reopened.towns).unwrap(),
                preview[&c]
            );
            reopened.ensure_column(c).unwrap();
        }
        if rules == RoadRules::IndependentGuide {
            check_both_ways(&reopened.terrain, &points);
        }
    }
}

#[test]
fn road_reverse_preview_partial_checkpoint_and_edited_steps() {
    let fresh = VoxelWorld::new(12345).unwrap();
    let dir = directory();
    let legacy = v26_spawn(&fresh, &dir.path().join("world3d.bin"), RoadRules::Legacy);
    assert_eq!(legacy.towns.roads.rules(), RoadRules::Legacy);
    let old = check_edited_road(legacy);
    assert_eq!(old.len(), 64);
    assert_eq!(old, check_edited_road(fresh));
}

fn check_edited_road(mut w: VoxelWorld) -> Vec<Point> {
    use crate::voxel::terrain;
    let dir = directory();
    let path = dir.path().join("world3d.bin");
    let pair = [[-300, -104], [-286, -293]];
    let route = w.towns.roads.patch([-19, -11]).unwrap().roads[&pair].clone();
    let mut cols = BTreeSet::new();
    for t in route.footprint() {
        cols.insert([t.pos[0].div_euclid(16), t.pos[2].div_euclid(16)]);
    }
    let original = w.terrain.clone();
    let containers = w.containers.clone();
    let preview: BTreeMap<_, _> = cols
        .iter()
        .rev()
        .map(|&c| (c, terrain::preview(12345, c, &w.towns).unwrap()))
        .collect();
    assert_eq!(w.terrain, original);
    assert_eq!(w.containers, containers);
    let mut edit = None;
    for &c in cols.iter().take(cols.len().div_ceil(2)) {
        w.ensure_column(c).unwrap();
        for tile in route.in_column(c) {
            let [x, y, z] = tile.pos;
            if road_step(w.terrain.get([x, y + 1, z])) {
                edit = Some([x, y + 1, z]);
            }
        }
    }
    let edit = edit.unwrap();
    let old_step = w.terrain.get(edit);
    w.terrain.set(edit, AIR);
    w.save(&path).unwrap();
    let mut reopened = VoxelWorld::load(&path).unwrap();
    assert_eq!(reopened.towns.roads.rules(), w.towns.roads.rules());
    for &c in cols.iter().rev() {
        reopened.ensure_column(c).unwrap();
        let mut expected = preview[&c].clone();
        if [edit[0].div_euclid(16), edit[2].div_euclid(16)] == c {
            expected
                [(edit[0].rem_euclid(16) + edit[2].rem_euclid(16) * 16 + edit[1] * 256) as usize] =
                AIR;
        }
        for (y, section) in expected.as_chunks::<4096>().0.iter().enumerate() {
            assert_eq!(
                reopened
                    .terrain
                    .chunk([c[0] * 16, y as i32 * 16, c[1] * 16]),
                section
            );
        }
        assert_eq!(*reopened.towns.roads.patch(c).unwrap().roads[&pair], *route);
    }
    // Restore the mined tread only after checking persistence of the edit.
    reopened.terrain.set(edit, old_step);
    let points: Vec<_> = route.centerline.iter().map(|t| t.center.pos).collect();
    println!(
        "town road {:?} to {:?}, {} cells",
        points.first(),
        points.last(),
        points.len()
    );
    check_both_ways(&reopened.terrain, &points);
    points
}

#[test]
fn cold_stream_and_superseded_teleport_never_commit_stale_geometry() {
    let mut w = VoxelWorld::new(17).unwrap();
    let (tx, mut rx) = tokio::sync::mpsc::channel(256);
    w.register_player(1, tx).unwrap();
    let old = [-1280, 1280];
    w.chat(1, "/tp -20479.5 110 20480.5".into()).unwrap();
    let started = Instant::now();
    w.resume_teleports();
    assert!(w.players[&1].actions.teleport.is_some());
    assert!(!w.terrain.has_column(old));
    w.tick += 15;
    w.chat(1, "/tp -200.5 110 300.5".into()).unwrap();
    let mut peak = std::time::Duration::ZERO;
    let mut frames = 0;
    while w.players[&1].actions.teleport.is_some() || w.players[&1].view.sent_columns.len() < 49 {
        let now = Instant::now();
        w.tick();
        peak = peak.max(now.elapsed());
        frames += 1;
        while rx.try_recv().is_ok() {}
        assert!(!w.terrain.has_column(old));
        assert!(started.elapsed().as_secs() < 30);
        std::thread::sleep(std::time::Duration::from_millis(5));
    }
    assert_eq!(w.players[&1].view.sent_columns.len(), 49);
    assert!(w.terrain.nearby_known([-200.5, 110., 300.5]));
    println!(
        "cold travel and stream frames={frames} elapsed={:?} peak_tick={peak:?}",
        started.elapsed()
    );
}

#[test]
fn road_castle_gate_connects_through_rotated_walls() {
    let mut w = VoxelWorld::new(12345).unwrap();
    let catalog = structures::catalog().unwrap();
    let s = catalog
        .road_sites(12345, [-3, -6])
        .into_iter()
        .find(|s| s.center == [-552, -1144])
        .unwrap();
    assert_eq!(s.exits.len(), 1);
    let pair = [s.center, [-485, -1251]];
    let p = w.towns.roads.patch([-36, -72]).unwrap();
    let route = &p.roads[&pair];
    let g = s.exits[0];
    println!("castle {:?} gate {g:?}", pair);
    let [a, h, b] = g.at;
    let [dx, dz] = g.outward;
    let mut path: Vec<_> = route.centerline.iter().map(|t| t.center.pos).collect();
    if path[0] != g.at {
        path.reverse()
    }
    assert_eq!(path[0], g.at);
    let mut points = (1..=8)
        .rev()
        .map(|d| [a - dx * d, h, b - dz * d])
        .collect::<Vec<_>>();
    points.extend(path);
    for &[x, _, z] in &points {
        w.ensure_column([x.div_euclid(16), z.div_euclid(16)])
            .unwrap();
    }

    check_both_ways(&w.terrain, &points);
}

fn check_both_ways(terrain: &Grid, points: &[Point]) {
    let mut wounds = [Wound::default(); 6];
    wounds[4].damage = 100;
    wounds[5].damage = 100;
    for m in [Mobility::default(), Mobility::from_wounds(&wounds)] {
        let [x, y, z] = points[0];
        let height = if road_step(terrain.get([x, y + 1, z])) {
            1.5
        } else {
            1.0
        };
        let mut body = Body {
            position: [x as f32 + 0.5, y as f32 + height, z as f32 + 0.5],
            grounded: true,
            ..Default::default()
        };
        for &point in points.iter().chain(points.iter().rev()) {
            walk(terrain, &mut body, point, m).unwrap_or_else(|| panic!("{body:?} -> {point:?}"));
        }
    }
}

#[test]
fn expedition_bridge_survival() {
    use exa_simulation::distance;
    let mut w = VoxelWorld::new(200).unwrap();
    w.mode = GameMode::Survival;
    let (tx, mut rx) = tokio::sync::mpsc::channel(256);
    w.register_profile(1, [1; 16], "Walker".into(), tx).unwrap();
    let spawn = w.players[&1].character.body.position;
    assert_eq!(spawn, [26.5, 25., 32.5]);
    assert_eq!(w.npcs.len(), 3);
    let patch = w.towns.roads.patch([0, 0]).unwrap();
    let mut path = vec![[26, 32], [25, 32], [25, 31], [24, 31]];
    path.extend(
        patch.roads[&[[25, 31], [72, 40]]]
            .centerline
            .iter()
            .map(|s| {
                let [x, _, z] = s.center.pos;
                [x, z]
            }),
    );
    // West entrance to the grocer's aisle. Keep the starter loadout and
    // let the real stream, NPC pursuit, cooldowns and collision run throughout.
    path.extend((53..=61).map(|x| [x, 40]));
    path.extend((41..=50).map(|z| [61, z]));
    let mut seq = 0;
    let mut travel = |w: &mut VoxelWorld, [x, z]: Xz| {
        for _ in 0..240 {
            let p = &w.players[&1];
            let pos = p.character.body.position;
            assert!(p.character.hp > 0 && !p.actions.flying, "lost at {pos:?}");
            let dx = x as f32 + 0.5 - pos[0];
            let dz = z as f32 + 0.5 - pos[2];
            let enemy = w
                .npcs
                .all()
                .iter()
                .map(|n| n.body.position)
                .find(|&q| distance(q, pos) < 2.45);
            let input = if let Some([a, h, b]) = enemy {
                PlayerInput {
                    attack: true,
                    yaw: (a - pos[0]).atan2(pos[2] - b),
                    pitch: (h + 1. - pos[1] - exa_simulation::EYE_HEIGHT)
                        .atan2((a - pos[0]).hypot(b - pos[2])),
                    ..Default::default()
                }
            } else {
                if dx.hypot(dz) < 0.09 && p.character.body.grounded {
                    return;
                }
                PlayerInput {
                    forward: if dx.hypot(dz) > 0.08 { 1. } else { 0. },
                    yaw: dx.atan2(-dz),
                    ..Default::default()
                }
            };
            seq += 1;
            w.input_for_life(1, 1, seq, input).unwrap();
            w.tick();
            while rx.try_recv().is_ok() {}
        }
        panic!("blocked {:?} -> {x},{z}", w.players[&1].character.body);
    };
    for &p in &path {
        travel(&mut w, p);
    }
    let arrival = w.tick;
    assert!(w.npcs.len() < 3);
    let position = [63, 29, 50];
    let feet = w.players[&1].character.body.position;
    assert_eq!(
        exa_simulation::targeted_container(&w.terrain, feet, std::f32::consts::FRAC_PI_2, -0.5),
        Some(position)
    );
    let stock = &w.containers[&position].items[0];
    assert_eq!(stock.item_id, RATION);
    let quantity = stock.quantity;
    w.container_command(1, ContainerCommand::Open { position });
    w.container_command(
        1,
        ContainerCommand::Transfer {
            position,
            revision: 0,
            inventory_revision: w.players[&1].character.inventory.revision,
            slot: 0,
            target: None,
            quantity,
            deposit: false,
        },
    );
    assert!(w.containers[&position].items.is_empty());
    w.container_command(1, ContainerCommand::Close);
    let request = |w: &mut VoxelWorld, request_id, action| {
        w.needs_request(
            1,
            NeedsRequest {
                player_id: 1,
                generation: 1,
                revision: w.players[&1].character.inventory.revision,
                request_id,
                action,
            },
        )
    };
    assert!(w.needs_view(&w.players[&1]).food < 10000);
    request(
        &mut w,
        1,
        NeedsAction::Use {
            slot: 1,
            item_id: RATION.into(),
        },
    );
    assert_eq!(w.needs_view(&w.players[&1]).food, 10000);
    request(&mut w, 2, NeedsAction::Claim);
    assert_eq!(w.needs_view(&w.players[&1]).claim_in, 0);
    for &p in path.iter().rev() {
        travel(&mut w, p);
    }
    assert!(distance(w.players[&1].character.body.position, spawn) < 0.1);
    request(&mut w, 3, NeedsAction::Claim);
    let player = &w.players[&1];
    assert_eq!(w.needs_view(player).claim_in, 1800);
    let slots = &player.character.inventory.slots;
    assert_eq!(slots[1].as_ref().unwrap().quantity, 2 + quantity);
    let tool = slots[0].as_ref().unwrap().instance.unwrap();
    assert!(tool.durability < 60);
    println!(
        "cells={} arrival={arrival} roundtrip={} hp={} NPCs={} tool={} rations={quantity}",
        path.len() - 1,
        w.tick,
        player.character.hp,
        w.npcs.len(),
        tool.durability
    );
    let dir = directory();
    let save = dir.path().join("world.bin");
    w.save(&save).unwrap();
    let mut reopened = VoxelWorld::load(&save).unwrap();
    reopened.ensure_column([3, 3]).unwrap();
    assert_eq!(reopened.containers[&position], w.containers[&position]);
    assert_eq!(reopened.npcs.len(), w.npcs.len());
    let (tx, _rx) = tokio::sync::mpsc::channel(256);
    reopened
        .register_profile(1, [1; 16], "Walker".into(), tx)
        .unwrap();
    request(&mut reopened, 4, NeedsAction::Claim);
    assert_eq!(&reopened.players[&1].character.inventory.slots, slots);
    assert_eq!(reopened.needs_view(&reopened.players[&1]).claim_in, 1800);
}
