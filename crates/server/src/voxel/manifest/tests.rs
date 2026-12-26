use super::*;
use std::{collections::BTreeMap, fs, path::PathBuf};

fn checkpoint(path: &Path) -> Save {
    VoxelWorld::fixture(17).save(path).unwrap();
    let bytes = fs::read(path).unwrap();
    decode(&bytes).unwrap()
}

fn encode(save: &Save) -> Vec<u8> {
    let mut bytes = b"DNG3D001".to_vec();
    rmp_serde::encode::write(&mut bytes, save).unwrap();
    bytes
}

fn files(root: &Path) -> BTreeMap<PathBuf, Vec<u8>> {
    let mut files_by_path = BTreeMap::new();
    for entry in fs::read_dir(root).unwrap() {
        let path = entry.unwrap().path();
        if path.is_dir() {
            files_by_path.extend(files(&path));
        } else {
            files_by_path.insert(path.clone(), fs::read(path).unwrap());
        }
    }
    files_by_path
}

fn rejected(path: &Path, bytes: Vec<u8>, reason: &str) {
    fs::write(path, bytes).unwrap();
    let root = path.parent().unwrap();
    let before = files(root);
    let error = VoxelWorld::load(path).err().expect("invalid save accepted");
    assert_eq!(error.to_string(), reason);
    assert_eq!(files(root), before);
}

#[test]
fn decoding_precedes_static_checks_in_manifest_error_order() {
    let dir = crate::test_dir("manifest");
    let path = dir.path().join("world.bin");
    let mut save = checkpoint(&path);
    // Add faults in reverse order so every new one must take priority.
    save.chunk_archive = None;
    rejected(&path, encode(&save), "missing chunk checkpoint");
    save.items = Some(vec![]);
    rejected(&path, encode(&save), "flat data in chunk-based world");
    save.frontier = None;
    rejected(&path, encode(&save), "missing frontier reference");
    save.towns = None;
    rejected(&path, encode(&save), "missing or unexpected town archive");
    save.mode = Some(GameMode::Survival);
    rejected(&path, encode(&save), "missing or unexpected survival state");
    save.clock = None;
    rejected(&path, encode(&save), "missing world calendar");
    save.mode = None;
    rejected(&path, encode(&save), "missing world mode");
    save.industry_archive = None;
    rejected(
        &path,
        encode(&save),
        "missing entity or industry checkpoint",
    );
    save.size[1] -= 1;
    rejected(&path, encode(&save), "unsupported 3D save dimensions");
    let mut extended = encode(&save);
    extended.push(0xc0);
    rejected(&path, extended, "trailing world manifest data");
}

#[test]
fn mixed_archives_fail_before_uuid_frontier_and_region_checks() {
    let dir = crate::test_dir("manifest");
    let path = dir.path().join("world.bin");
    let mut save = checkpoint(&path);
    save.seed += 1;
    save.frontier.as_mut().unwrap().generation.clear();
    rejected(&path, encode(&save), "frontier checkpoint mismatch");
    let mismatch = "checkpoint generation mismatch";
    let other = Some(uuid::Uuid::from_u128(1).to_string());
    save.player_archive = other.clone();
    rejected(&path, encode(&save), mismatch);
    save.player_archive.clone_from(&save.chunk_archive);
    save.entity_archive = other.clone();
    rejected(&path, encode(&save), mismatch);
    save.entity_archive.clone_from(&save.chunk_archive);
    save.industry_archive = other;
    rejected(&path, encode(&save), mismatch);
    save.chunk_archive = Some(uuid::Uuid::nil().to_string());
    rejected(&path, encode(&save), mismatch);
    save.player_archive.clone_from(&save.chunk_archive);
    save.entity_archive.clone_from(&save.chunk_archive);
    save.industry_archive.clone_from(&save.chunk_archive);
    rejected(&path, encode(&save), "invalid checkpoint reference");
}

#[test]
fn region_identity_precedes_columns_and_player_archive_precedes_clock() {
    let dir = crate::test_dir("manifest");
    let path = dir.path().join("world.bin");
    let mut save = checkpoint(&path);
    save.clock.as_mut().unwrap().advance_tick();
    rejected(
        &path,
        encode(&save),
        "world calendar exceeds simulation tick",
    );
    let generation = save.player_archive.as_ref().unwrap();
    let players = path
        .with_extension("players")
        .join(format!("{generation}.rkyv"));
    fs::rename(&players, players.with_extension("held")).unwrap();
    rejected(&path, encode(&save), "open archive");
    save.generated_columns = None;
    rejected(&path, encode(&save), "missing generated column manifest");
    save.seed += 1;
    rejected(&path, encode(&save), "region index seed mismatch");
}

#[test]
fn generated_columns_must_match_exactly_once_in_any_order() {
    let dir = crate::test_dir("manifest");
    let path = dir.path().join("world.bin");
    let mut save = checkpoint(&path);
    let columns = save.generated_columns.as_mut().unwrap();
    columns.reverse();
    let first = columns[0];
    fs::write(&path, encode(&save)).unwrap();
    VoxelWorld::load(&path).unwrap();

    let mismatch = "missing or unexpected generated columns";
    let last = save.generated_columns.as_mut().unwrap().pop().unwrap();
    rejected(&path, encode(&save), mismatch);
    save.generated_columns.as_mut().unwrap().push(first);
    rejected(&path, encode(&save), mismatch);
    save.generated_columns.as_mut().unwrap().push(last);
    rejected(&path, encode(&save), mismatch);
    let columns = save.generated_columns.as_mut().unwrap();
    columns.pop();
    *columns.last_mut().unwrap() = [-1, -1];
    rejected(&path, encode(&save), mismatch);
}
