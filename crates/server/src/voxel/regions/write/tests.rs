use super::*;

fn snapshot_files(root: &Path) -> BTreeMap<PathBuf, Vec<u8>> {
    let mut files = BTreeMap::new();
    for entry in fs::read_dir(root).unwrap() {
        let path = entry.unwrap().path();
        if path.is_dir() {
            files.extend(snapshot_files(&path));
        } else {
            files.insert(path.clone(), fs::read(path).unwrap());
        }
    }
    files
}

#[test]
fn exclusive_collisions_preserve_all_existing_bytes_and_allow_retry() {
    let dir = crate::test_dir("region-tests");
    let path = dir.path().join("world.bin");
    let mut world = VoxelWorld::fixture(17);
    terrain::ensure_column(&mut world.terrain, 17, [-1, 0]).unwrap();
    world.save(&path).unwrap();
    // Reuse the west region, then create a replacement for the east region.
    world.terrain.set([0, 112, 0], PLANK);
    let generation = uuid::Uuid::new_v4();
    let east = path
        .with_extension("chunks")
        .join(format!("r-0-0-{generation}.rkyv"));
    let archives = archive_directories()
        .map(|ext| path.with_extension(ext).join(format!("{generation}.rkyv")));
    for collision in std::iter::once(east).chain(archives) {
        fs::write(&collision, b"reserved by another writer").unwrap();
        let before = snapshot_files(dir.path());
        let snapshot = world.snapshot_for(&path).unwrap();
        let instances = snapshot.external_instances().unwrap();
        let writer = world.checkpoints.committed.lock().unwrap();
        let error = snapshot
            .publish(writer.as_ref(), instances, generation)
            .err()
            .expect("exclusive creation succeeded");
        drop(writer);
        assert_eq!(
            error.downcast_ref::<std::io::Error>().unwrap().kind(),
            std::io::ErrorKind::AlreadyExists
        );
        assert_eq!(
            snapshot_files(dir.path()),
            before,
            "collision at {collision:?}"
        );
        fs::remove_file(&collision).unwrap();
    }

    assert_eq!(
        VoxelWorld::load(&path).unwrap().terrain.get([0, 112, 0]),
        AIR
    );
    world.save(&path).unwrap();
    assert_eq!(VoxelWorld::load(&path).unwrap().terrain, world.terrain);
}

#[test]
fn manifest_write_error_rolls_back_the_temporary_and_new_region() {
    let dir = crate::test_dir("region-tests");
    let path = dir.path().join("world.bin");
    let world = VoxelWorld::fixture(37);
    world.save(&path).unwrap();
    let before = snapshot_files(dir.path());
    let saved: Save = rmp_serde::from_slice(&before[&path][8..]).unwrap();
    let frame = world.snapshot_for(&path).unwrap();
    let generation = uuid::Uuid::new_v4().to_string();
    let expected = fd::Checkpoint {
        generation: &generation,
        seed: frame.seed,
        world_tick: frame.tick,
        clock: frame.clock,
        mode: frame.mode,
        counts: frame.frontier.counts().unwrap(),
    };
    let mut pending = PendingCheckpoint::begin(&path, expected).unwrap();
    let partitions = partition(frame.terrain, frame.containers, frame.items).unwrap();
    let (regions, _) = pending.write_regions(partitions, None).unwrap();
    let region = regions[&[0, 0]].reference.path(&path);
    assert!(region.is_file());
    // A read-only handle deterministically fails write_all, even with elevated privileges.
    pending.manifest = fs::File::open(&pending.temp).unwrap();
    assert!(pending.commit(&saved).unwrap_err().is::<std::io::Error>());
    assert_eq!(snapshot_files(dir.path()), before);
}
