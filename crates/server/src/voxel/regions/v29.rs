//! Publication and rejection with real immutable files. Corruption cases
//! always start from a readable checkpoint and assert the failing layer.
use super::*;

fn directory() -> tempfile::TempDir {
    let root =
        Path::new(env!("CARGO_MANIFEST_DIR")).join("../../target/r7-c1c2c-validation/worlds");
    fs::create_dir_all(&root).unwrap();
    tempfile::tempdir_in(root).unwrap()
}

fn manifest(path: &Path) -> Save {
    let bytes = fs::read(path).unwrap();
    assert!(bytes.starts_with(b"DNG3D001"));
    rmp_serde::from_slice(&bytes[8..]).unwrap()
}

fn encode(save: &Save) -> Vec<u8> {
    let mut bytes = b"DNG3D001".to_vec();
    bytes.extend(rmp_serde::to_vec(save).unwrap());
    bytes
}

// Only the isolated test's files, including sidecars, backups and temporaries.
fn files(dir: &Path) -> BTreeMap<PathBuf, Vec<u8>> {
    let mut out = BTreeMap::new();
    for entry in fs::read_dir(dir).unwrap() {
        let path = entry.unwrap().path();
        if path.is_dir() {
            out.extend(files(&path));
        } else {
            out.insert(path.clone(), fs::read(path).unwrap());
        }
    }
    out
}

fn rejected(path: &Path, reason: &str) {
    let root = path.parent().unwrap();
    let before = files(root);
    let err = VoxelWorld::open_or_create(path, GameMode::Sandbox)
        .err()
        .expect("bad world accepted");
    assert!(
        format!("{err:#}").contains(reason),
        "expected {reason}, got {err:#}"
    );
    assert_eq!(files(root), before);
}

#[test]
fn unsupported_world_versions_fail_before_payload_decode_without_changing_files() {
    let dir = directory();
    let path = dir.path().join("world.bin");
    for version in (0..WORLD_VERSION).chain([WORLD_VERSION + 1, u32::MAX]) {
        let mut bytes = b"DNG3D001".to_vec();
        // An incompatible body must never reach the current version's decoder.
        bytes.extend(rmp_serde::to_vec(&(version, "different layout")).unwrap());
        fs::write(&path, bytes).unwrap();
        rejected(&path, &format!("unsupported 3D save version {version},"));
    }
}

#[test]
fn v29_missing_mixed_corrupt_and_trailing_frontier_never_fall_back() {
    let dir = directory();
    let path = dir.path().join("world.bin");
    let w = VoxelWorld::fixture(49);
    w.save(&path).unwrap();
    let first = manifest(&path).frontier.unwrap();
    let other = fs::read(archive_path(&path, FRONTIER, &first.generation)).unwrap();
    w.save(&path).unwrap();
    VoxelWorld::load(&path).unwrap();
    let file = archive_path(
        &path,
        FRONTIER,
        &manifest(&path).frontier.unwrap().generation,
    );
    let good = fs::read(&file).unwrap();
    fs::remove_file(&file).unwrap();
    rejected(&path, "stat frontier");
    fs::write(&file, other).unwrap();
    rejected(&path, "frontier checkpoint mismatch");
    let mut bad = good.clone();
    bad[0] ^= 1;
    fs::write(&file, bad).unwrap();
    rejected(&path, "invalid archive magic");
    let mut bad = good.clone();
    *bad.last_mut().unwrap() ^= 1;
    fs::write(&file, bad).unwrap();
    rejected(&path, "frontier checksum mismatch");
    let mut extended = good.clone();
    extended.push(0);
    for bytes in [&good[..good.len() - 1], extended.as_slice()] {
        fs::write(&file, bytes).unwrap();
        rejected(&path, "truncated archive");
    }
    fs::write(&file, good).unwrap();
    VoxelWorld::load(&path).unwrap();
}

#[test]
fn v29_manifest_requires_exact_tail_counts_generation_and_end() {
    let dir = directory();
    let path = dir.path().join("world.bin");
    let mut w = VoxelWorld::fixture(31);
    w.mode = GameMode::Survival;
    w.save(&path).unwrap();
    let good = fs::read(&path).unwrap();
    assert_eq!(&good[8..12], &[0xdc, 0, 16, 29]);
    for case in 0..11 {
        let mut save: Save = rmp_serde::from_slice(&good[8..]).unwrap();
        let reference = save.frontier.as_mut().unwrap();
        let reason = match case {
            0 => {
                save.frontier = None;
                "missing frontier reference"
            }
            1 => {
                save.version = 28;
                "unsupported 3D save version 28"
            }
            2 => {
                reference.generation = uuid::Uuid::new_v4().to_string();
                "frontier checkpoint mismatch"
            }
            3 => {
                reference.counts.vehicles += 1;
                "frontier record count mismatch"
            }
            4 => {
                reference.counts.residents += 1;
                "frontier record count mismatch"
            }
            5 => {
                reference.counts.scores += 1;
                "frontier record count mismatch"
            }
            6 => {
                reference.counts.scores = u32::MAX;
                "frontier count exceeds domain limit"
            }
            7 | 8 => {
                let id = if case == 7 {
                    uuid::Uuid::nil().to_string()
                } else {
                    "AAAAAAAA-AAAA-AAAA-AAAA-AAAAAAAAAAAA".to_owned()
                };
                reference.generation.clone_from(&id);
                save.player_archive = Some(id.clone());
                save.entity_archive = Some(id.clone());
                save.industry_archive = Some(id.clone());
                save.chunk_archive = Some(id);
                "invalid checkpoint reference"
            }
            9 => {
                reference.generation.clear();
                "frontier checkpoint mismatch"
            }
            _ => "trailing world manifest data",
        };
        let mut bytes = encode(&save);
        if case == 10 {
            bytes.push(0);
        }
        fs::write(&path, bytes).unwrap();
        rejected(&path, reason);
    }
    let save: Save = rmp_serde::from_slice(&good[8..]).unwrap();
    let tail = rmp_serde::to_vec(&save.frontier).unwrap();
    let prefix = good.strip_suffix(tail.as_slice()).unwrap();
    for (version, reason) in [
        (28, "unsupported 3D save version"),
        (29, "missing frontier reference"),
    ] {
        let mut nil = prefix.to_vec();
        nil[11] = version;
        nil.push(0xc0);
        fs::write(&path, nil).unwrap();
        rejected(&path, reason);
    }
    fs::write(&path, good).unwrap();
    VoxelWorld::load(&path).unwrap();
}

#[test]
fn v29_failed_publication_cleans_only_new_files_and_stale_cross_path_is_rejected() {
    let dir = directory();
    let path = dir.path().join("world.bin");
    let alternate = dir.path().join("copy.bin");
    let mut w = VoxelWorld::fixture(37);
    w.save(&path).unwrap();
    let old = files(dir.path());
    let stale = w.snapshot_for(&alternate).unwrap();
    let tmp = path.with_extension("tmp");
    fs::write(&tmp, b"reserved").unwrap();
    assert_eq!(
        w.save(&path).unwrap_err().to_string(),
        "create checkpoint temporary manifest"
    );
    assert_eq!(fs::read(&tmp).unwrap(), b"reserved");
    fs::remove_file(tmp).unwrap();
    // Force the last directory creation to fail after the other four writes.
    let blocked = alternate.with_extension(FRONTIER);
    fs::write(&blocked, b"reserved").unwrap();
    let before = files(dir.path());
    assert_eq!(
        w.save(&alternate).unwrap_err().to_string(),
        "create frontier directory"
    );
    assert_eq!(files(dir.path()), before);
    fs::remove_file(blocked).unwrap();
    // Rename onto a directory fails after the fifth immutable file was written.
    fs::create_dir(&alternate).unwrap();
    assert!(w
        .save(&alternate)
        .unwrap_err()
        .to_string()
        .contains("replace 3D save"));
    assert_eq!(files(dir.path()), old);
    fs::remove_dir(&alternate).unwrap();
    w.tick += 1;
    w.save(&path).unwrap();
    assert_eq!(stale.write().unwrap_err().to_string(), "stale checkpoint");
    assert!(!alternate.exists());
    let committed = files(dir.path());
    w.save(&alternate).unwrap();
    for (p, bytes) in committed {
        assert_eq!(fs::read(p).unwrap(), bytes);
    }
    assert_eq!(VoxelWorld::load(&path).unwrap().tick, w.tick);
    assert_eq!(VoxelWorld::load(&alternate).unwrap().tick, w.tick);
}
