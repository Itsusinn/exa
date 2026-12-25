use super::*;
use crate::voxel::{terrain, Save, VoxelWorld};
use exa_protocol::*;
use exa_simulation::{container_reachable, grid::Grid, overlaps_grid, step_in_grid};
use std::{collections::VecDeque, fs, path::Path, time::Instant};

const REGION: [i32; 2] = [-2, -1];
const SEED: u64 = 12345;
const TOOL: [i32; 3] = [-256, 29, -77];

fn dir() -> tempfile::TempDir {
    let path = Path::new(env!("CARGO_MANIFEST_DIR")).join("../../target/r3d");
    fs::create_dir_all(&path).unwrap();
    tempfile::tempdir_in(path).unwrap()
}
fn columns(w: &VoxelWorld) -> Vec<Column> {
    let site = w.towns.planner.candidate(REGION).unwrap();
    let [min, max] = site.bounds().map(|p| p.map(|v| v.div_euclid(16)));
    (min[0]..=max[0])
        .flat_map(|x| (min[1]..=max[1]).map(move |z| [x, z]))
        .collect()
}
#[test]
fn town_distribution() {
    for seed in [12345, 17, 200, 91827] {
        let planner = planner(seed, Default::default()).unwrap();
        let start = Instant::now();
        let mut sizes = BTreeSet::new();
        let mut counts = BTreeSet::new();
        let mut found = 0;
        for x in -16..16 {
            for z in -16..16 {
                let region = [x, z];
                if let Some(t) = planner.layout(region) {
                    let site = planner.candidate(region).unwrap();
                    assert!(!structures::catalog()
                        .unwrap()
                        .intersects(seed, site.bounds()));
                    assert!((8..=18).contains(&t.lots.len()));
                    assert!((48..=79).contains(&t.radius));
                    sizes.insert(2 * t.radius + 1);
                    counts.insert(t.lots.len());
                    found += 1;
                }
            }
        }
        println!(
            "seed={seed} plans={found}/1024 elapsed={:?} sizes={sizes:?} buildings={counts:?}",
            start.elapsed()
        );
        assert!(found > 0 && found < 1024 && sizes.len() > 10 && counts.len() > 5);
    }
}

fn feet([x, y, z]: [i32; 3]) -> [f32; 3] {
    [x as f32 + 0.5, y as f32 + 1., z as f32 + 0.5]
}

// A real 30 Hz character, not just a flood fill of neighboring heights.
// Stop at each cell and settle on its actual tread before changing direction.
fn advance(grid: &Grid, mut body: Body, to: [i32; 3]) -> Option<Body> {
    let [x, mut y, z] = feet(to);
    if road_step(grid.get([to[0], to[1] + 1, to[2]])) {
        y += 0.5;
    }
    for _ in 0..36 {
        let [a, h, b] = body.position;
        let d = (x - a).hypot(z - b);
        if d < 0.12 && (y - h).abs() < 0.1 && body.grounded {
            return Some(body);
        }
        step_in_grid(
            &mut body,
            PlayerInput {
                forward: if d > 0.1 { 1. } else { 0. },
                yaw: (x - a).atan2(b - z),
                ..Default::default()
            },
            grid,
            &[],
        );
    }
    None
}

#[test]
fn real_streets_reach_every_shop_without_jumps_and_level_thresholds() {
    let mut w = VoxelWorld::new(SEED).unwrap();
    let start = Instant::now();
    for c in columns(&w) {
        w.ensure_column(c).unwrap();
    }
    let layout = w.towns.planner.layout(REGION).unwrap();
    println!(
        "{} columns {:?}, {} roads, {} lots",
        columns(&w).len(),
        start.elapsed(),
        layout.roads.len(),
        layout.lots.len()
    );
    let grid = &w.terrain;
    let mut queue = VecDeque::new();
    let roads: BTreeMap<_, _> = layout
        .roads
        .iter()
        .map(|&[x, y, z]| {
            assert_eq!(grid.get([x, y, z]), GRAVEL);
            let mut p = feet([x, y, z]);
            if road_step(grid.get([x, y + 1, z])) {
                p[1] += 0.5;
            }
            assert!(!overlaps_grid(p, grid));
            ([x, z], y)
        })
        .collect();
    let [x, y, z] = layout.exits[2].at;
    queue.push_back([x, z]);
    let mut reached = BTreeMap::from([(
        [x, z],
        Body {
            position: feet([x, y, z]),
            grounded: true,
            ..Default::default()
        },
    )]);
    let mut climbs = 0;
    while let Some(p) = queue.pop_front() {
        for [dx, dz] in [[1, 0], [0, 1], [-1, 0], [0, -1]] {
            let q = [p[0] + dx, p[1] + dz];
            let Some(&h) = roads.get(&q) else { continue };
            if reached.contains_key(&q) {
                continue;
            }
            let target = [q[0], h, q[1]];
            let up = h > roads[&p];
            if up {
                climbs += 1;
            }
            let moved = advance(grid, reached[&p], target)
                .unwrap_or_else(|| panic!("{:?} -> {target:?}", reached[&p]));
            reached.insert(q, moved);
            queue.push_back(q);
        }
    }
    println!("tested {} road cells, {climbs} uphill moves", reached.len());
    assert!(climbs > 0);
    assert_eq!(reached.len(), roads.len());
    let mut turns = BTreeSet::new();
    let mut stock = 0;
    for lot in &layout.lots {
        turns.insert(lot.rotation);
        let [x, y, z] = lot.street;
        let [a, _, b] = lot.origin;
        let (dx, dz) = ((a - x) / 7, (b - z) / 7);
        let mut body = reached[&[x, z]];
        let mut reachable = BTreeSet::new();
        for i in 1..=9 {
            let cell = [x + dx * i, y, z + dz * i];
            if i == 3 {
                assert_eq!(cell, lot.entrance)
            }
            body = advance(grid, body, cell).unwrap_or_else(|| panic!("blocked at {cell:?}"));
            for &pos in w.containers.keys() {
                if container_reachable(grid, body.position, pos) {
                    reachable.insert(pos);
                }
            }
        }
        let expected: Vec<_> = w
            .containers
            .keys()
            .filter(|p| {
                (lot.min[0]..=lot.max[0]).contains(&p[0])
                    && (lot.min[1]..=lot.max[1]).contains(&p[2])
            })
            .collect();
        assert_eq!(
            expected.len(),
            match lot.usage {
                BuildingUse::Home | BuildingUse::Clinic => 2,
                _ => 4,
            }
        );
        for p in expected {
            assert!(reachable.contains(p), "unreachable {p:?}");
            stock += 1;
        }
    }
    println!("reachable containers={stock}");
    assert_eq!(turns.len(), 4);
}

#[test]
fn preview_shuffle_reopen_and_evict_preserve_edited_town_and_tool_identity() {
    let mut a = VoxelWorld::new(SEED).unwrap();
    let mut b = VoxelWorld::new(SEED).unwrap();
    let mut cols = columns(&a);
    let before = a.containers.clone();
    let now = Instant::now();
    let preview: BTreeMap<_, _> = cols
        .iter()
        .map(|&c| (c, terrain::preview(SEED, c, &a.towns).unwrap()))
        .collect();
    println!("{} preview columns in {:?}", cols.len(), now.elapsed());
    assert!(a.towns.snapshot().starts.is_empty());
    assert_eq!(a.containers, before);
    for &c in cols.iter().rev() {
        assert!(!a.terrain.has_column(c));
        b.ensure_column(c).unwrap();
        for y in 0..8 {
            assert_eq!(
                b.terrain.chunk([16 * c[0], 16 * y, 16 * c[1]]),
                preview[&c][4096 * y as usize..4096 * (y as usize + 1)]
            );
        }
    }
    cols.sort_by_key(|&[x, z]| ecology::hash(5, x, 0, z));
    let split = cols.len() / 2;
    for &c in &cols[..split] {
        a.ensure_column(c).unwrap();
    }
    let [x, _, z] = TOOL;
    let column = [x.div_euclid(16), z.div_euclid(16)];
    a.ensure_column(column).unwrap();
    let tool = a.containers[&TOOL].items[0].clone();
    assert_eq!(tool.item_id, CROWBAR);
    assert!(tool.instance.is_some());
    assert_eq!(a.containers[&TOOL], b.containers[&TOOL]);
    let edit = [x, 28, z];
    for world in [&mut a, &mut b] {
        world.terrain.set(edit, BASALT);
        let c = world.containers.get_mut(&TOOL).unwrap();
        c.items.clear();
        c.revision += 1;
    }
    let d = dir();
    let path = d.path().join("world3d.bin");
    a.save(&path).unwrap();
    println!(
        "halfway manifest bytes={}",
        fs::metadata(&path).unwrap().len()
    );
    let mut reopened = VoxelWorld::load(&path).unwrap();
    let pinned = reopened.towns.snapshot().starts.pop().unwrap().1;
    reopened.towns.planner.layout([REGION[0] + 24, REGION[1]]);
    for &c in &cols {
        assert!(Arc::ptr_eq(&pinned, &reopened.towns.start(c).unwrap().1));
        if !reopened.terrain.has_column(c) {
            assert_eq!(
                terrain::preview(SEED, c, &reopened.towns).unwrap(),
                preview[&c]
            );
        }
        reopened.ensure_column(c).unwrap();
    }
    assert_eq!(reopened.containers, b.containers);
    assert_eq!(reopened.terrain, b.terrain);
    reopened.save(&path).unwrap();
    assert_eq!(VoxelWorld::load(&path).unwrap().containers, b.containers);
}

#[test]
fn v24_exact_manifest_freezes_partial_old_column_and_preserves_other_archives() {
    let d = dir();
    let path = d.path().join("legacy.bin");
    let mut w = VoxelWorld::new(SEED).unwrap();
    w.mode = GameMode::Survival;
    let (tx, _rx) = tokio::sync::mpsc::channel(512);
    w.register_profile(1, [7; 16], "Survivor".into(), tx)
        .unwrap();
    w.players.get_mut(&1).unwrap().character.hp = 61;
    w.tick();
    // Only a sliver of the corner column overlaps the reservation. Even
    // without a house in this column it must veto the whole future town.
    let c = columns(&w)[0];
    let [x, z] = c.map(|p| p * 16);
    let old = terrain::generate_column(SEED, c, None, None).unwrap();
    for (i, section) in old.as_chunks::<4096>().0.iter().enumerate() {
        assert!(w.terrain.apply_chunk([x, i as i32 * 16, z], section));
    }
    let edit = [x + 8, 109, z + 8];
    w.terrain.set(edit, BASALT);
    let device = crate::assembly::tests::device(1, EquipmentKind::Tank, [x + 8, 110, z + 8]);
    w.terrain.equipment.insert(1, device.clone());
    *w.industry.next_equipment_id_for_test_mut() = 2;
    w.industry.ledger_for_test_mut().pump_work_j = 123.;
    w.save(&path).unwrap();
    // v24 ends at survival in the manifest and at deaths inside survival.
    let mut bytes = fs::read(&path).unwrap();
    assert_eq!(&bytes[8..12], &[0xdc, 0, 16, 29]);
    let mut save: Save = rmp_serde::from_slice(&bytes[8..]).unwrap();
    crate::voxel::regions::v7_fixture(&path, &save);
    save.version = 24;
    save.frontier = None;
    save.towns = None;
    save.survival.as_mut().unwrap().progression = None;
    assert_eq!(rmp_serde::to_vec(&save.survival).unwrap()[0], 0x99);
    bytes.truncate(8);
    bytes.extend(rmp_serde::to_vec(&save).unwrap());
    assert_eq!(bytes[8], 0x9e);
    fs::write(&path, &bytes).unwrap();
    let mut originals = Vec::new();
    for ext in ["chunks", "industry", "players", "entities"] {
        for entry in fs::read_dir(path.with_extension(ext)).unwrap() {
            let file = entry.unwrap();
            originals.push((
                path.with_extension(format!("v24.bak.{ext}"))
                    .join(file.file_name()),
                fs::read(file.path()).unwrap(),
            ));
        }
    }
    let mut loaded = VoxelWorld::open_or_create(&path, GameMode::Sandbox).unwrap();
    assert_eq!(fs::read(&path).unwrap(), bytes);
    assert_eq!(loaded.mode, GameMode::Survival);
    assert_eq!(loaded.terrain.get(edit), BASALT);
    assert_eq!(loaded.terrain.equipment[&1], device);
    assert_eq!(loaded.industry.ledger(), w.industry.ledger());
    assert_eq!(
        rmp_serde::to_vec(&loaded.captured_survival()).unwrap(),
        rmp_serde::to_vec(&w.captured_survival()).unwrap()
    );
    let other = [-16, -5];
    assert!(loaded.towns.start(other).is_none());
    let natural = terrain::generate_column(SEED, other, None, None).unwrap();
    assert_eq!(
        terrain::preview(SEED, other, &loaded.towns).unwrap(),
        natural
    );
    loaded.ensure_column(other).unwrap();
    loaded.ensure_column(c).unwrap();
    assert_eq!(loaded.npcs.len(), w.npcs.len());
    assert!(!loaded.containers.contains_key(&TOOL));
    loaded.save(&path).unwrap();
    assert_eq!(fs::read(path.with_extension("v24.bak")).unwrap(), bytes);
    for (copy, data) in originals {
        assert_eq!(fs::read(copy).unwrap(), data)
    }
    let restored = VoxelWorld::load(&path).unwrap();
    assert_eq!(restored.terrain.get(edit), BASALT);
    assert_eq!(restored.terrain.equipment[&1], device);
    assert_eq!(restored.towns.frozen.as_ref(), &w.terrain.columns());
    assert!(restored.towns.start(other).is_none());
    assert!(restored.towns.planner.layout([-2, 0]).is_some());
    assert!(restored.towns.planner.layout([0, 0]).is_none());
}

#[test]
fn corrupted_or_wrong_version_town_facts_never_overwrite_a_checkpoint() {
    let d = dir();
    let path = d.path().join("world.bin");
    let mut w = VoxelWorld::new(SEED).unwrap();
    w.ensure_column([-16, -5]).unwrap();
    w.save(&path).unwrap();
    let original = fs::read(&path).unwrap();
    for variant in 0..11 {
        let mut save: Save = rmp_serde::from_slice(&original[8..]).unwrap();
        let a = save.towns.as_mut().unwrap();
        match variant {
            0 => a.rules += 1,
            1 => a.templates ^= 1,
            2 => a.starts.clear(),
            3 => a.starts.push(a.starts[0].clone()),
            4 => a.starts[0].1.roads[0][1] = i32::MAX,
            5 => a.starts[0].1.lots[0].rotation = 4,
            6 => a.frozen.push([0, 0]),
            7 => {} // Write an explicit nil below to keep frontier in slot 16.
            8 => {
                save.version = 24;
                save.frontier = None;
            }
            9 => save.version = crate::voxel::regions::WORLD_VERSION + 1,
            _ => {}
        }
        let current = (variant == 8).then(|| crate::voxel::regions::v7_fixture(&path, &save));
        let mut bytes = original[..8].to_vec();
        if variant == 7 {
            let tail = rmp_serde::to_vec(&save.frontier).unwrap();
            let towns = rmp_serde::to_vec(&save.towns).unwrap();
            bytes.extend(
                original[8..]
                    .strip_suffix(tail.as_slice())
                    .unwrap()
                    .strip_suffix(towns.as_slice())
                    .unwrap(),
            );
            bytes.push(0xc0);
            bytes.extend(tail);
        } else {
            bytes.extend(rmp_serde::to_vec(&save).unwrap());
        }
        if variant == 10 {
            bytes.push(0)
        }
        fs::write(&path, &bytes).unwrap();
        assert!(VoxelWorld::open_or_create(&path, GameMode::Sandbox).is_err());
        assert_eq!(fs::read(&path).unwrap(), bytes);
        assert!(!path.with_extension("v24.bak").exists());
        if let Some((ip, bytes)) = current {
            fs::write(ip, bytes).unwrap();
        }
    }
}

#[test]
fn positive_town_grades_only_the_streets_and_lots_and_preserves_deep_caves() {
    let towns = Towns::new(SEED, Default::default()).unwrap();
    let r = [2, 3];
    let layout = towns.planner.layout(r).unwrap();
    let mut graded = BTreeMap::new();
    for &[x, y, z] in &layout.roads {
        assert!(graded.insert([x, z], y).is_none());
    }
    let mut levels = BTreeSet::new();
    for lot in &layout.lots {
        levels.insert(lot.origin[1]);
        for x in lot.min[0]..=lot.max[0] {
            for z in lot.min[1]..=lot.max[1] {
                assert!(graded.insert([x, z], lot.origin[1]).is_none());
            }
        }
    }
    assert!(levels.len() > 1);
    let mut cut = false;
    let mut fill = false;
    let site = towns.planner.candidate(r).unwrap();
    let [min, max] = site.bounds();
    let mut untouched = 0;
    let mut columns = BTreeSet::new();
    for p in graded.keys() {
        columns.insert(p.map(|v| v.div_euclid(16)));
    }
    for c in columns {
        let natural = terrain::generate_column(SEED, c, None, None).unwrap();
        let preview = terrain::preview(SEED, c, &towns).unwrap();
        for i in 0..256 {
            let p = [c[0] * 16 + i % 16, c[1] * 16 + i / 16];
            let limit = if let Some(&h) = graded.get(&p) {
                let s = ecology::surface(SEED, p[0], p[1]);
                cut |= h < s.height;
                fill |= h > s.height;
                assert!(h.abs_diff(s.height) <= 2 && !s.water);
                for y in h - 6..h {
                    assert_eq!(preview[(i + y * 256) as usize], STONE);
                }
                h - 6
            } else {
                if (0..2).all(|n| (min[n]..=max[n]).contains(&p[n])) {
                    untouched += 1;
                } else if towns
                    .roads
                    .patch(c)
                    .unwrap()
                    .in_column(c)
                    .unwrap()
                    .iter()
                    .any(|t| [t.pos[0], t.pos[2]] == p)
                {
                    // Only the new external connectors may change other cells.
                    continue;
                }
                WORLD_HEIGHT
            };
            for y in 0..limit {
                let k = (i + y * 256) as usize;
                assert_eq!(natural[k], preview[k]);
            }
        }
    }
    assert!(cut && fill && untouched > 1000);
}

#[test]
fn expedition_density() {
    use std::collections::HashSet;
    for seed in [12345, 17, 200, 91827] {
        let mut world = VoxelWorld::new(seed).unwrap();
        let initial = world.terrain.columns();
        let mut towns = 0;
        let mut buildings = 0;
        let mut containers = 0;
        let mut area = 0;
        let mut totals = [0u32; 4];
        let mut tools = HashSet::new();
        // Fixed 1536 m square per seed. Count the entire town for each
        // accepted region, including homes whose pantry may roll empty.
        for x in -4..4 {
            for z in -4..4 {
                let Some(layout) = world.towns.planner.layout([x, z]) else {
                    continue;
                };
                towns += 1;
                area += (layout.radius * 2 + 1).pow(2);
                buildings += layout.lots.len();
                let mut services = [0; 2];
                for lot in &layout.lots {
                    let [a, b] = lot.min.map(|v| v.div_euclid(16));
                    let [c, d] = lot.max.map(|v| v.div_euclid(16));
                    for i in a..=c {
                        for j in b..=d {
                            world.ensure_column([i, j]).unwrap();
                        }
                    }
                    let mut stock = [0; 4];
                    let mut groceries = [0; 2];
                    let mut count = 0;
                    for (&[i, _, j], chest) in &world.containers {
                        if !(lot.min[0]..=lot.max[0]).contains(&i)
                            || !(lot.min[1]..=lot.max[1]).contains(&j)
                        {
                            continue;
                        }
                        count += 1;
                        if matches!(lot.usage, BuildingUse::Grocer | BuildingUse::Clinic) {
                            assert_eq!(chest.items.len(), 1);
                        }
                        for item in &chest.items {
                            let k = [RATION, DRINK, BANDAGE, CROWBAR]
                                .iter()
                                .position(|s| *s == item.item_id)
                                .unwrap();
                            if lot.usage == BuildingUse::Grocer {
                                assert!(k < 2 && (1..=2).contains(&item.quantity));
                                groceries[k] += 1;
                            }
                            if lot.usage == BuildingUse::Clinic {
                                assert!(k == 2 && (2..=3).contains(&item.quantity));
                            }
                            if k == 3 {
                                let tool = item.instance.unwrap();
                                assert_eq!(item.quantity, 1);
                                assert!(
                                    (12..=48).contains(&tool.durability) && tools.insert(tool.uuid)
                                );
                            }
                            stock[k] += item.quantity;
                            totals[k] += item.quantity;
                        }
                    }
                    containers += count;
                    match lot.usage {
                        BuildingUse::Grocer => {
                            services[0] += 1;
                            assert_eq!(count, 4);
                            assert_eq!(groceries, [2, 2]);
                            assert!(stock[..2].iter().all(|n| (2..=4).contains(n)));
                        }
                        BuildingUse::Clinic => {
                            services[1] += 1;
                            assert_eq!(count, 2);
                            assert!((4..=6).contains(&stock[2]));
                        }
                        BuildingUse::Warehouse => {
                            assert_eq!(count, 4);
                            assert_eq!(stock[3], 1);
                        }
                        BuildingUse::Home => assert_eq!(count, 2),
                    }
                }
                assert!(services.iter().all(|&n| n > 0));
            }
        }
        assert!(towns > 0);
        world.audit_population("town", &initial);
        println!("seed={seed} towns={towns}/64 area={area} lots={buildings} containers={containers} ration/water/bandage/tool={totals:?}");
    }
}

impl VoxelWorld {
    pub(crate) fn expedition_stops() -> Vec<[Column; 2]> {
        // Plan destinations separately, without warming the measured world.
        let planner = planner(SEED, Default::default()).unwrap();
        let mut stops = Vec::new();
        for x in -8..8 {
            for z in -8..8 {
                if let Some(layout) = planner.layout([x, z]) {
                    let [a, _, b] = layout
                        .lots
                        .iter()
                        .find(|lot| lot.usage == BuildingUse::Grocer)
                        .unwrap()
                        .street;
                    stops.push([a, b]);
                }
            }
        }
        assert!(stops.len() >= 24);
        stops
            .iter()
            .zip(stops.iter().rev())
            .take(12)
            .map(|(&a, &b)| [a, b])
            .collect()
    }
    pub(crate) fn reached_town(&self, id: u32, [x, z]: Column) -> bool {
        let p = &self.players[&id];
        assert!(p.view.sent_columns.len() <= 49);
        p.actions.teleport.is_none()
            && p.view.sent_columns.len() == 49
            && crate::voxel::column_at(p.character.body.position)
                == [x.div_euclid(16), z.div_euclid(16)]
    }
    pub(crate) fn expedition_inventory(&self) -> &BTreeMap<[i32; 3], ContainerSnapshot> {
        &self.containers
    }
    pub(crate) fn road_occupancy(&self) -> [usize; 3] {
        self.towns.roads.occupancy()
    }
}
