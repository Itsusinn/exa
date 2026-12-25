//! R6 G2c final stopped F1b station. Only read the pinned local mirror as
//! bytes. Even the first legacy load writes backups and needs its own copy.
use super::*;
use exa_model::{
    progression::Skill,
    UtilityInventory::{DrinkingWater, Fuel},
};
use exa_simulation::{
    equipment::{connected, ports},
    utility::water_connection,
};
use std::time::SystemTime;
use uuid::Uuid;

const WORLD: &str = "world3d.bin";
const PLAYER: &str = "227ac516-5c04-4508-9a5d-62d97f8e53f4";
const HAMMER: &str = "8f9d44cf-b64a-4811-a858-9c4ffbe754d9";
const LEGACY: &str = "26932e14-144a-4698-9567-cf98c1b114e5";
// Relative names, lengths and SHA256 from f1b-final-hashes.log, never copied.log.
const SOURCE: [(&str, u64, &str); 12] = [
    (
        "1.uuid",
        36,
        "DAA39E664C2839DBF46E9591DEB9FCBAE462865F30B7E193939AA21328589ACE",
    ),
    (
        "1.uuid.lock",
        0,
        "E3B0C44298FC1C149AFBF4C8996FB92427AE41E4649B934CA495991B7852B855",
    ),
    (
        "world3d.bin",
        734,
        "28819186BF25EF04F96445FFF0730E76B31CBBBC188C6BDF9D3855E64E38D979",
    ),
    (
        "world3d.bin.lock",
        0,
        "E3B0C44298FC1C149AFBF4C8996FB92427AE41E4649B934CA495991B7852B855",
    ),
    (
        "world3d.chunks/26932e14-144a-4698-9567-cf98c1b114e5.rkyv",
        328,
        "3BD779C40563E236180D55032B39304204EF30FDC2F0D901DC80494BB3AA2B36",
    ),
    (
        "world3d.chunks/r--1--1-3ce78f74-f75e-4b2d-93af-ca978bff351a.rkyv",
        27024,
        "7AEE6FD717F1E724D2237A86EB1CA856F1BA18541576FC10630F3E48D30DA5DB",
    ),
    (
        "world3d.chunks/r--1-0-047b700f-5293-4df1-a879-4195746638fa.rkyv",
        76784,
        "97CC39D128B6341C6E4B7C7B0D9D7A261547DBA9B996E914DBFEFB6DF3372D44",
    ),
    (
        "world3d.chunks/r-0--1-3ce78f74-f75e-4b2d-93af-ca978bff351a.rkyv",
        67856,
        "89A759F61FA789AA92DFA78684D90C06119B04840E16C24A96675F7BB39E8F58",
    ),
    (
        "world3d.chunks/r-0-0-b9294e60-ff23-403e-9c0c-b2c7dadeb84c.rkyv",
        175000,
        "FCB12ECCC9D4E683352478CA4EE145A8B990E60D9A1FE49EECFF7216D3F4FB30",
    ),
    (
        "world3d.entities/26932e14-144a-4698-9567-cf98c1b114e5.rkyv",
        1128,
        "F26A80E2139FD5045D5788351E35A982F865D9AD8CD881AFB956ACC39EF1CA04",
    ),
    (
        "world3d.industry/26932e14-144a-4698-9567-cf98c1b114e5.rkyv",
        3008,
        "85DC15F60269AB61CFB545DA87F14BA3A57D31423934F3A4DEC0B48CE92EACC6",
    ),
    (
        "world3d.players/26932e14-144a-4698-9567-cf98c1b114e5.rkyv",
        388,
        "6A9D3CCBE3DEDE89E5B23E04ACC889AD0702E2362819B675B43DB06513E7B4F1",
    ),
];

fn plain(path: &Path, directory: bool) -> fs::Metadata {
    let m = fs::symlink_metadata(path).unwrap_or_else(|e| panic!("{}: {e}", path.display()));
    #[cfg(windows)]
    {
        use std::os::windows::fs::MetadataExt;
        assert_eq!(m.file_attributes() & 0x400, 0, "reparse point {path:?}");
        // Stable Rust lacks Windows link counts. Check the pinned mirror
        // with PowerShell before and after running this ignored test.
    }
    #[cfg(unix)]
    if !directory {
        use std::os::unix::fs::MetadataExt;
        assert_eq!(m.nlink(), 1);
    }
    assert!(if directory { m.is_dir() } else { m.is_file() }, "{path:?}");
    m
}

type Image = BTreeMap<PathBuf, Vec<u8>>;
type Times = BTreeMap<PathBuf, SystemTime>;

fn source(root: &Path) -> (Image, Times) {
    use std::io::Read;
    let mut names = BTreeSet::new();
    for entry in fs::read_dir(root).unwrap() {
        let p = entry.unwrap().path();
        let name = p.strip_prefix(root).unwrap();
        if LEGACY_ARCHIVES
            .iter()
            .any(|ext| name == Path::new(&format!("world3d.{ext}")))
        {
            plain(&p, true);
            for child in fs::read_dir(&p).unwrap() {
                let path = child.unwrap().path();
                plain(&path, false);
                names.insert(path.strip_prefix(root).unwrap().to_owned());
            }
        } else {
            plain(&p, false);
            names.insert(name.to_owned());
        }
    }
    assert_eq!(
        names,
        SOURCE
            .map(|(p, _, _)| PathBuf::from(p))
            .into_iter()
            .collect()
    );
    let mut bytes = Image::new();
    let mut times = Times::new();
    for (name, len, sha) in SOURCE {
        let p = root.join(name);
        let meta = plain(&p, false);
        assert!(meta.permissions().readonly(), "writable mirror {p:?}");
        assert_eq!(meta.len(), len);
        let mut file = fs::File::open(&p).unwrap();
        let mut data = Vec::new();
        file.read_to_end(&mut data).unwrap();
        assert_eq!(data.len() as u64, len);
        let digest = rustls::crypto::aws_lc_rs::cipher_suite::TLS13_AES_128_GCM_SHA256
            .tls13()
            .unwrap()
            .common
            .hash_provider
            .hash(&data);
        let mut actual = String::new();
        for byte in digest.as_ref() {
            use std::fmt::Write;
            write!(actual, "{byte:02X}").unwrap();
        }
        assert_eq!(actual, sha, "{name}");
        times.insert(name.into(), meta.modified().unwrap());
        bytes.insert(name.into(), data);
    }
    (bytes, times)
}

// Include empty directories in failure checks. All paths are relative to
// this test's exclusive workspace. No loader ever sees the source mirror.
fn snapshot(dir: &Path) -> (Image, Times) {
    let mut image = Image::new();
    let mut times = Times::new();
    let mut pending = vec![dir.to_owned()];
    while let Some(folder) = pending.pop() {
        for entry in fs::read_dir(folder).unwrap() {
            let entry = entry.unwrap();
            let path = entry.path();
            let name = path.strip_prefix(dir).unwrap().to_owned();
            let is_dir = entry.file_type().unwrap().is_dir();
            let m = plain(&path, is_dir);
            times.insert(name.clone(), m.modified().unwrap());
            if is_dir {
                pending.push(path);
            } else {
                image.insert(name, fs::read(path).unwrap());
            }
        }
    }
    (image, times)
}

fn copy(dir: &Path, image: &Image) -> PathBuf {
    fs::create_dir(dir).unwrap();
    let mut folders = BTreeSet::new();
    for (name, data) in image {
        assert!(name
            .components()
            .all(|c| matches!(c, std::path::Component::Normal(_))));
        let path = dir.join(name);
        let parent = path.parent().unwrap();
        if parent != dir && folders.insert(parent.to_owned()) {
            fs::create_dir(parent).unwrap();
        }
        fs::File::create_new(path).unwrap().write_all(data).unwrap();
    }
    assert_eq!(&snapshot(dir).0, image);
    dir.join(WORLD)
}

fn character(w: &VoxelWorld) {
    use Skill::{Carpentry, FirstAid, Mechanics};
    let uuid = *Uuid::parse_str(PLAYER).unwrap().as_bytes();
    assert_eq!(w.saved_players.len(), 1);
    let raw = &w.saved_players[&uuid];
    let (body, bag) = raw.restore().unwrap();
    assert_eq!(raw.uuid, uuid);
    assert!(body.grounded && raw.health == 100.);
    assert_eq!((bag.selected, bag.revision, bag.slots.len()), (1, 0, 36));
    for (i, slot) in bag.slots.iter().enumerate() {
        let expected = match i {
            0 => Some(("exa:drinking_water", 11)),
            1 => Some(("exa:craft/stone_hammer", 1)),
            2 => Some(("exa:ration", 1)),
            3 => Some(("exa:bandage", 2)),
            4 => Some(("exa:pipe", 7)),
            6 => Some(("exa:utility/cable", 17)),
            _ => None,
        };
        assert_eq!(
            slot.as_ref().map(|s| (s.item_id.as_str(), s.quantity)),
            expected,
            "slot {i}"
        );
        let instance = slot.as_ref().and_then(|s| s.instance);
        if i == 1 {
            let tool = instance.unwrap();
            assert_eq!(Uuid::from_bytes(tool.uuid).to_string(), HAMMER);
            assert_eq!(tool.durability, 13);
            assert!(w.restored_instances.contains(&tool.uuid));
        } else {
            assert!(instance.is_none());
        }
    }
    let s = &w.survival;
    assert_eq!(s.lives.len(), 1);
    let life = s.lives[&uuid];
    assert!(life.generation == 1 && life.died_at.is_none());
    let progress = &s.progression.as_ref().unwrap()[&uuid];
    assert_eq!(progress.generation(), life.generation);
    assert!(progress.profession().is_none());
    assert_eq!(
        [Carpentry, FirstAid, Mechanics].map(|skill| progress.experience(skill)),
        [6, 0, 24]
    );
    let needs = serde_json::to_value(s.bodies[&uuid]).unwrap();
    assert_eq!(needs["food"], 9636);
    assert_eq!(needs["water"], 9945);
    let claim = needs["claimed"].as_u64().unwrap();
    assert!(claim <= w.clock.elapsed_ticks());
    assert_eq!(
        (claim + 1800 * 30 - w.clock.elapsed_ticks()).div_ceil(30),
        1781
    );
    println!(
        "player={PLAYER} life={life:?} hp={} needs={needs} bag={bag:?} xp=[6,0,24]",
        raw.health
    );
}

fn machinery(path: &Path, key: &str, w: &VoxelWorld) {
    use EquipmentKind::{Cable, Generator, Pipe, Pump, Tank, Valve, WaterIntake, WaterPurifier};
    let file = archive_path(path, "industry", key);
    assert!(fs::read(&file).unwrap().starts_with(b"DNGIND08"));
    let a = industry_data::read(&file).unwrap();
    assert_eq!(
        (a.data_version, a.generation.as_str(), a.revision, a.next_id),
        (8, key, 443, 17)
    );
    assert_eq!(
        (w.industry.revision(), w.industry.next_equipment_id()),
        (443, 17)
    );
    let d = &w.terrain.equipment;
    assert_eq!(d.len(), 15);
    assert!(a.restore(&w.terrain).unwrap().iter().eq(d.iter()));
    let budget = industry::power::budget(w).unwrap();
    for (id, kind, x, z) in [
        (1, Tank, 27, 40),
        (2, Pump, 29, 40),
        (3, Valve, 30, 40),
        (4, Pipe, 31, 40),
        (5, Tank, 32, 40),
        (6, WaterIntake, 27, 39),
        (7, Cable, 29, 39),
        (8, WaterPurifier, 32, 39),
        (9, Cable, 27, 38),
        (10, Cable, 28, 38),
        (11, Cable, 29, 38),
        (16, Cable, 30, 38),
        (13, Cable, 31, 38),
        (14, Cable, 32, 38),
        (15, Generator, 30, 37),
    ] {
        let e = &d[&id];
        assert_eq!((e.kind, e.origin, e.axis), (kind, [x, 48, z], 0));
        assert!(e.valid() && !e.pump_reversed && !e.unit_enabled && e.opening == 1.);
        assert_eq!(e.enabled, matches!(id, 2 | 6 | 8));
        assert_eq!(
            e.utility,
            match id {
                8 => Some(DrinkingWater(30)),
                15 => Some(Fuel(1_146_190_809)),
                _ => None,
            }
        );
        if !matches!(id, 1 | 5) {
            assert!(e.contents.is_empty() && e.internal_energy_j == 0.);
        }
        if !matches!(id, 1 | 3 | 4 | 5) {
            assert_eq!(
                budget.connection(id),
                Some(exa_process::power::Connection::Connected { grid_id: 7 })
            );
        }
    }
    for id in 1..5 {
        assert!(connected(ports(&d[&id])[1], ports(&d[&(id + 1)])[0]));
    }
    assert_eq!(w.terrain.get([26, 47, 39]), WATER);
    for (id, tank, source) in [(6, 1, Some([26, 47, 39])), (8, 5, None)] {
        let link = water_connection(&w.terrain, d[&id].kind, d[&id].origin).unwrap();
        assert_eq!((link.tank_id, link.source), (tank, source));
    }
    for (id, liters) in [(1, 1675.8166081601441), (5, 93.68339183985792)] {
        let e = &d[&id];
        assert_eq!(e.contents.len(), 1);
        assert_eq!(e.contents[0].material, "icheme:water");
        let volume = e.contents[0].moles * 0.01801528;
        assert!((volume - liters).abs() < 1e-9 && e.internal_energy_j > 0.);
        println!("tank #{id}: {volume} L, {} J", e.internal_energy_j);
    }
    let l = &a.ledger;
    assert_eq!(a.ledger, w.industry.ledger());
    assert!((l.injected_moles * 0.01801528 - 1790.).abs() < 1e-8);
    assert!((l.drained_moles * 0.01801528 - 20.5).abs() < 1e-8);
    let mut dn = l.drained_moles - l.injected_moles;
    let mut energy = 0.;
    for id in [1, 5] {
        let tank = &d[&id];
        let mol = tank.contents[0].moles;
        let kg = mol * 0.01801528;
        let level = kg / 1000. / (std::f64::consts::PI * 0.9 * 0.9);
        dn += mol;
        energy += tank.internal_energy_j + kg * 9.80665 * (f64::from(tank.origin[1]) + level / 2.);
    }
    let de = energy + l.drained_energy_j - l.injected_energy_j - l.pump_work_j;
    assert!(dn.abs() < 1e-8 && de.abs() < 1e-5);
    assert!((l.pump_work_j - 5709.169591992897).abs() < 1e-6);
    println!("balance dn={dn} mol de={de} J");
    assert!(a.ledger.valid_for(d.values()));
    assert_eq!(
        a.ledger.utility,
        industry_data::UtilityLedger {
            fuel_loaded_mj: 1_200_000_000,
            fuel_discarded_mj: 0,
            pump_mj: 5_709_191,
            intake_mj: 35_800_000,
            purifier_mj: 12_300_000,
            produced: 41,
            collected: 11
        }
    );
    println!(
        "industry v8 revision={} next={} ledger={:?}",
        a.revision, a.next_id, a.ledger
    );
}

fn frontier(w: &VoxelWorld) -> fd::Counts {
    let data = w.frontier_snapshot().unwrap();
    assert_eq!(data.fleet.next_id, 1);
    assert!(data.fleet.vehicles.is_empty());
    assert_eq!(data.energy, fd::Energy::default());
    assert!(w.frontier.roster.is_some() && data.roster.residents.is_empty());
    assert_eq!(
        (data.roster.seed, data.roster.as_of),
        (w.world_seed, w.clock.elapsed_ticks())
    );
    let lives = &w.survival.lives;
    assert_eq!(data.roster.scores.len(), lives.len());
    for score in &data.roster.scores {
        assert_eq!(score.generation, lives[&score.uuid].generation);
        assert_eq!((score.valley_aid, score.road_crew), (0, 0));
    }
    println!("frontier={data:?}");
    data.counts().unwrap()
}

fn check(path: &Path, w: &VoxelWorld, version: u32) -> String {
    let save = manifest(path);
    assert_eq!(save.version, version);
    assert_eq!(
        (w.world_seed, w.mode, w.tick),
        (12345, GameMode::Survival, 6558)
    );
    assert_eq!(save.clock, Some(w.clock));
    assert_eq!(save.mode, Some(w.mode));
    assert_eq!(save.seed, w.world_seed);
    let key = save.chunk_archive.unwrap();
    for other in [
        save.player_archive,
        save.entity_archive,
        save.industry_archive,
    ] {
        assert_eq!(other.as_ref(), Some(&key));
    }
    for ext in LEGACY_ARCHIVES {
        plain(&archive_path(path, ext, &key), false);
    }
    let counts = frontier(w);
    if version == 28 {
        assert_eq!(key, LEGACY);
        assert!(save.frontier.is_none() && !path.with_extension(FRONTIER).try_exists().unwrap());
        assert!(fs::read(path).unwrap().starts_with(b"DNG3D001\x9f\x1c"));
    } else {
        assert_eq!(version, 29);
        let reference = save.frontier.unwrap();
        assert_eq!(reference.generation, key);
        assert_eq!(reference.counts, counts);
        assert!(fs::read(path)
            .unwrap()
            .starts_with(b"DNG3D001\xdc\x00\x10\x1d"));
        assert!(fs::read(archive_path(path, FRONTIER, &key))
            .unwrap()
            .starts_with(b"DNGFRT01"));
    }
    let index = read_index(path, &key).unwrap();
    assert_eq!(index.regions.len(), 4);
    for region in [[-1, -1], [-1, 0], [0, -1], [0, 0]] {
        plain(&region_path(path, &key, region), false);
    }
    let columns = w.terrain.columns();
    assert_eq!(
        save.generated_columns
            .unwrap()
            .into_iter()
            .collect::<BTreeSet<_>>(),
        columns
    );
    let towns = save.towns.unwrap();
    assert!(towns.roads.is_some());
    assert_eq!(
        rmp_serde::to_vec(&towns).unwrap(),
        rmp_serde::to_vec(&w.towns.snapshot().archive(w.world_seed)).unwrap()
    );
    assert_eq!(
        rmp_serde::to_vec(&save.survival.unwrap()).unwrap(),
        rmp_serde::to_vec(&w.survival).unwrap()
    );
    assert_eq!(
        fs::read_to_string(path.with_file_name("1.uuid")).unwrap(),
        PLAYER
    );
    assert!(w.ground.items_for_test().is_empty() && w.players.is_empty());
    println!(
        "v{version} generation={key} tick={} calendar={} columns={} towns={}",
        w.tick,
        w.clock.elapsed_ticks(),
        columns.len(),
        serde_json::to_value(&towns).unwrap()
    );
    character(w);
    machinery(path, &key, w);
    key
}

fn preserved(old: &VoxelWorld, w: &VoxelWorld) {
    assert_eq!(w.clock, old.clock);
    assert_eq!(w.saved_players, old.saved_players);
    assert_eq!(w.terrain, old.terrain);
    assert_eq!(w.containers, old.containers);
    assert_eq!(
        w.ground.items_for_test().clone(),
        old.ground.items_for_test().clone()
    );
    assert_eq!(
        w.captured_entities().unwrap(),
        old.captured_entities().unwrap()
    );
    assert_eq!(w.industry.ledger(), old.industry.ledger());
    assert_eq!(
        w.frontier_snapshot().unwrap(),
        old.frontier_snapshot().unwrap()
    );
    assert_eq!(
        rmp_serde::to_vec(&w.survival).unwrap(),
        rmp_serde::to_vec(&old.survival).unwrap()
    );
    let towns = |world: &VoxelWorld| {
        rmp_serde::to_vec(&world.towns.snapshot().archive(world.world_seed)).unwrap()
    };
    assert_eq!(towns(old), towns(w));
}

// Project the real backup back onto its original names. The two locks and
// account belong to the test harness, not to backup_version.
fn backup(dir: &Path, original: &Image) -> (Image, Times) {
    let (files, times) = snapshot(dir);
    let mut restored = Image::new();
    let mut stamps = Times::new();
    for (name, time) in times {
        let Some(first) = name
            .iter()
            .next()
            .unwrap()
            .to_str()
            .unwrap()
            .strip_prefix("world3d.v28")
        else {
            continue;
        };
        assert!(
            first == ".bak"
                || LEGACY_ARCHIVES
                    .iter()
                    .any(|ext| first == format!(".bak.{ext}"))
        );
        if let Some(data) = files.get(&name) {
            let dest = if first == ".bak" {
                PathBuf::from(WORLD)
            } else {
                PathBuf::from(format!("world3d{}", first.strip_prefix(".bak").unwrap()))
                    .join(name.file_name().unwrap())
            };
            assert!(restored.insert(dest, data.clone()).is_none());
        }
        stamps.insert(name, time);
    }
    assert_eq!((restored.len(), stamps.len()), (9, 13));
    for sidecar in ["1.uuid", "1.uuid.lock", "world3d.bin.lock"] {
        let name = Path::new(sidecar);
        assert_eq!(files[name], original[name]);
        restored.insert(name.into(), files[name].clone());
    }
    assert_eq!(&restored, original);
    (restored, stamps)
}

// Each image already passed a real open in the positive path. Re-copy it
// byte for byte before exactly one fault. Do not open a good v28 in the
// fault directory: that would pre-create the very backup under test.
fn faults(
    root: &Path,
    image: &Image,
    version: u32,
    other_industry: &[u8],
    other_frontier: Option<&[u8]>,
) {
    let case = |label: &str| {
        let path = copy(&root.join(format!("v{version}-{label}")), image);
        let save = manifest(&path);
        assert_eq!(save.version, version);
        (path, save.chunk_archive.unwrap())
    };
    let reject = |path: &Path, reason: &str| {
        let dir = path.parent().unwrap();
        assert!(plain(path, false).len() > 0);
        let before = snapshot(dir);
        let err = VoxelWorld::open_or_create(path, GameMode::Sandbox)
            .err()
            .expect("accepted damaged station");
        assert!(
            format!("{err:#}").contains(reason),
            "expected {reason}, got {err:#}"
        );
        if matches!(reason, "open archive" | "stat frontier") {
            assert_eq!(
                err.downcast_ref::<std::io::Error>().unwrap().kind(),
                std::io::ErrorKind::NotFound
            );
        }
        assert_eq!(snapshot(dir), before);
        println!("{} rejected unchanged: {err:#}", dir.display());
    };
    for ext in LEGACY_ARCHIVES
        .into_iter()
        .chain(other_frontier.map(|_| FRONTIER))
    {
        let (path, key) = case(&format!("missing-{ext}"));
        fs::remove_file(archive_path(&path, ext, &key)).unwrap();
        reject(
            &path,
            if ext == FRONTIER {
                "stat frontier"
            } else {
                "open archive"
            },
        );
    }
    let (path, key) = case("missing-region");
    fs::remove_file(region_path(&path, &key, [-1, 0])).unwrap();
    reject(&path, "open archive");

    let (path, key) = case("industry-magic");
    let file = archive_path(&path, "industry", &key);
    let mut data = fs::read(&file).unwrap();
    assert!(data.starts_with(b"DNGIND08"));
    data[0] ^= 1;
    fs::write(file, data).unwrap();
    reject(&path, "invalid archive magic");

    let (path, key) = case("industry-mixed");
    let file = archive_path(&path, "industry", &key);
    fs::write(&file, other_industry).unwrap();
    assert_ne!(industry_data::read(&file).unwrap().generation, key);
    reject(&path, "industry checkpoint identity mismatch");

    let (path, _) = case("missing-progression");
    let mut save = manifest(&path);
    let records = save
        .survival
        .as_mut()
        .unwrap()
        .progression
        .as_mut()
        .unwrap();
    assert_eq!(records.len(), 1);
    records.clear();
    fs::write(&path, encode(&save)).unwrap();
    assert_eq!(manifest(&path).version, version);
    reject(&path, "survival profile count mismatch");

    if let Some(bytes) = other_frontier {
        let (path, key) = case("frontier-mixed");
        let file = archive_path(&path, FRONTIER, &key);
        assert_ne!(fs::read(&file).unwrap(), bytes);
        fs::write(file, bytes).unwrap();
        reject(&path, "frontier checkpoint mismatch");
        let (path, key) = case("frontier-checksum");
        let file = archive_path(&path, FRONTIER, &key);
        let mut data = fs::read(&file).unwrap();
        *data.last_mut().unwrap() ^= 1;
        fs::write(file, data).unwrap();
        reject(&path, "frontier checksum mismatch");
    }
}

#[test]
#[ignore = "requires verified stopped R6 F1b v28 in target/r7-c1c3-validation/r6-copy"]
fn stopped_v28_station_upgrade_and_rollback() {
    let root = Path::new(env!("CARGO_MANIFEST_DIR"))
        .parent()
        .unwrap()
        .parent()
        .unwrap()
        .join("target/r7-c1c3-validation");
    let base = root.join("r6-copy");
    for dir in base
        .ancestors()
        .filter(|p| p.has_root())
        .collect::<Vec<_>>()
        .into_iter()
        .rev()
    {
        plain(dir, true);
    }
    let original = source(&base);
    let temp = tempfile::tempdir_in(&root).unwrap();
    let dir = temp.path().join("live");
    let path = copy(&dir, &original.0);
    let old = VoxelWorld::open_or_create(&path, GameMode::Sandbox).unwrap();
    check(&path, &old, 28);
    let (loaded, _) = snapshot(&dir);
    for (name, data) in &original.0 {
        assert_eq!(&loaded[name], data);
    }
    assert_eq!(loaded.len(), 21);
    let saved = backup(&dir, &original.0);

    old.checkpoint().unwrap();
    let first = VoxelWorld::open_or_create(&path, GameMode::Sandbox).unwrap();
    let key = check(&path, &first, 29);
    assert_ne!(key, LEGACY);
    preserved(&old, &first);
    assert_eq!(backup(&dir, &original.0), saved);
    let industry = fs::read(archive_path(&path, "industry", &key)).unwrap();
    let frontier = fs::read(archive_path(&path, FRONTIER, &key)).unwrap();

    first.checkpoint().unwrap();
    let committed = snapshot(&dir);
    let second = VoxelWorld::load(&path).unwrap();
    let next = check(&path, &second, 29);
    assert_ne!(key, next);
    assert_ne!(next, LEGACY);
    preserved(&old, &second);
    assert_eq!(snapshot(&dir), committed);
    assert_eq!(backup(&dir, &original.0), saved);

    let rollback = copy(&temp.path().join("rollback"), &saved.0);
    let restored = VoxelWorld::load(&rollback).unwrap();
    check(&rollback, &restored, 28);
    preserved(&old, &restored);
    backup(rollback.parent().unwrap(), &original.0);

    faults(temp.path(), &original.0, 28, &industry, None);
    faults(temp.path(), &committed.0, 29, &industry, Some(&frontier));
    assert_eq!(snapshot(&dir), committed);
    assert_eq!(source(&base), original);
    temp.close().unwrap();
    println!("R7-C1c3 PASS: v28 -> v29 twice, offline rollback, isolated rejection cases");
}
