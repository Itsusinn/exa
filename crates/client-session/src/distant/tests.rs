use super::*;

const CENTER: DistantTileKey = DistantTileKey {
    origin: [0, 0],
    stride: 1,
};

fn model_with_center() -> Client3d {
    let mut model = Client3d::default();
    assert!(model.distant.view(1, [0, 0]));
    assert!(model.distant.insert(1, CENTER, 1, vec![AIR; 32768]));
    model.ready = true;
    model
}

fn controlled_worker() -> (
    Mesher,
    mpsc::Receiver<Job>,
    mpsc::SyncSender<Option<ReadyMesh>>,
) {
    let (tx, jobs) = mpsc::sync_channel(1);
    let (replies, rx) = mpsc::sync_channel(1);
    let mut mesher = Mesher::default();
    mesher.channels = Some(Channels { tx, rx });
    (mesher, jobs, replies)
}

fn empty(key: Key) -> ReadyMesh {
    ReadyMesh {
        key,
        effective_stride: u16::from(key.tile.stride),
        mesh: Default::default(),
    }
}

fn job(origin: [i32; 2], stride: u8, blocks: Vec<u8>) -> Job {
    Job {
        key: Key {
            generation: 1,
            epoch: 1,
            tile: DistantTileKey { origin, stride },
            revision: 1,
            mesh_revision: 1,
        },
        serial: 0,
        blocks: blocks.into(),
    }
}

/* Exercise the native boundary of the verified transition.
 * Origin Rust: <none; new executable code>
 */
#[test]
fn worker_reply_requires_original_job_and_current_residency() {
    let mut model = Client3d::default();
    let mut work = job([0, 0], 1, vec![AIR; 32768]);
    let tile = work.key.tile;
    assert!(model.distant.view(1, [0, 0]));
    assert!(model.distant.insert(1, tile, 1, vec![AIR; 32768]));
    work.key.mesh_revision = model.distant.tiles[&tile].mesh_revision;
    let key = work.key;
    let done = || build(&work, &AtomicU64::new(0));
    assert!(model.distant.view(2, [1, 0]));
    let facts = resident(&model, key.tile);
    let mut wrong = MeshSlot::Building(Key { epoch: 2, ..key });
    assert!(!wrong.receive(done(), 1, facts));
    assert!(matches!(wrong, MeshSlot::Idle));
    let mut old = MeshSlot::Building(key);
    assert!(!old.receive(done(), 2, facts));
    let mut slot = MeshSlot::Building(key);
    assert!(slot.receive(done(), 1, facts));
    assert!(model.distant.view(3, [10, 0]));
    assert!(model.distant.tiles.contains_key(&tile));
    assert!(slot.take(1, resident(&model, key.tile), 3).is_none());
    assert!(model.distant.view(4, [1000, 1000]));
    assert!(model.distant.view(5, [0, 0]));
    assert!(model.distant.insert(5, tile, 1, vec![AIR; 32768]));
    assert_ne!(model.distant.tiles[&tile].mesh_revision, key.mesh_revision);
    let mut stale = MeshSlot::Building(key);
    assert!(!stale.receive(done(), 1, resident(&model, key.tile)));
}

#[test]
fn retained_results_survive_view_motion_but_not_edits_eviction_or_generation() {
    let mut model = Client3d::default();
    let tile = DistantTileKey {
        origin: [0, 0],
        stride: 1,
    };
    model.distant.view(1, [0, 0]);
    model.distant.insert(1, tile, 1, vec![STONE; 32768]);
    let mut job = job([0, 0], 1, vec![STONE; 32768]);
    job.key.mesh_revision = model.distant.tiles[&tile].mesh_revision;
    assert!(build(&job, &AtomicU64::new(1)).is_none());
    let mut mesher = Mesher::default();
    mesher.slot = MeshSlot::Ready(build(&job, &AtomicU64::new(0)).unwrap());
    model.distant.view(2, [1, 0]);
    assert_eq!(mesher.take(&mut model, 1).unwrap().key.epoch, 2);
    assert!(!model.distant.dirty.contains(&tile));
    mesher.slot = MeshSlot::Ready(build(&job, &AtomicU64::new(0)).unwrap());
    model.distant.insert(2, tile, 2, vec![AIR; 32768]);
    assert!(mesher.take(&mut model, 1).is_none());
    assert!(model.distant.dirty.contains(&tile));
    mesher.slot = MeshSlot::Ready(build(&job, &AtomicU64::new(0)).unwrap());
    assert!(mesher.take(&mut model, 2).is_none());
    model.distant.view(3, [1000, 1000]);
    assert!(model.distant.tiles.is_empty());
    assert!(model.terrain.solid([0, 5, 0]));
}

#[test]
fn reset_discards_already_queued_result_even_when_keys_are_reused() {
    let mut model = model_with_center();
    let (mut mesher, jobs, replies) = controlled_worker();
    mesher.pump(&mut model, 1);
    let job = jobs.try_recv().unwrap();
    let tile = job.key.tile;
    assert!(job.key.current(&model, 1));
    replies.try_send(build(&job, &AtomicU64::new(0))).unwrap();
    model.ready = false;
    mesher.reset();
    assert!(mesher.in_flight());
    assert!(mesher.take(&mut model, 1).is_none());
    assert!(!mesher.in_flight());
    assert!(model.distant.dirty.contains(&tile));
    assert_eq!(mesher.discarded, 1);
}

#[test]
fn empty_tile_is_a_completed_zero_geometry_result() {
    let result = build(&job([0, 0], 1, vec![AIR; 32768]), &AtomicU64::new(0)).unwrap();
    assert_eq!(result.mesh.vertex_count(), 0);
    assert_eq!(result.effective_stride, 1);
}

#[test]
fn peeking_ready_key_does_not_consume_result_or_clear_dirty_work() {
    let mut model = model_with_center();
    let (mut mesher, jobs, replies) = controlled_worker();
    mesher.pump(&mut model, 1);
    let job = jobs.try_recv().unwrap();
    let tile = job.key.tile;
    replies.try_send(Some(empty(job.key))).unwrap();
    for _ in 0..2 {
        assert_eq!(mesher.peek_key(&mut model, 1).unwrap().tile, tile);
        assert!(mesher.ready());
        assert!(model.distant.dirty.contains(&tile));
    }
    assert_eq!(mesher.take(&mut model, 1).unwrap().key.tile, tile);
    assert!(!mesher.ready());
    assert!(!model.distant.dirty.contains(&tile));
}

fn wait_for_mesh(mesher: &mut Mesher, model: &mut Client3d) -> ReadyMesh {
    let deadline = std::time::Instant::now() + std::time::Duration::from_secs(5);
    loop {
        if let Some(result) = mesher.take(model, 1) {
            return result;
        }
        assert!(mesher.error().is_none());
        assert!(
            std::time::Instant::now() < deadline,
            "bounded mesh worker did not finish"
        );
        std::thread::sleep(std::time::Duration::from_millis(1));
    }
}

#[test]
fn fallback_priority_only_reorders_received_work_and_resets() {
    let mut model = Client3d::default();
    model.distant.view(1, [0, 0]);
    model.ready = true;
    let center = DistantTileKey {
        origin: [0, 0],
        stride: 1,
    };
    let retiring = DistantTileKey {
        origin: [-64, 0],
        stride: 1,
    };
    for tile in [center, retiring] {
        assert!(model.distant.insert(
            1,
            tile,
            1,
            vec![AIR; distant_tile_block_count(tile).unwrap()],
        ));
    }
    let mut mesher = Mesher::default();
    mesher.set_fallback_columns([[64, 0], retiring.origin, center.origin].into_iter());
    assert_eq!(wait_for_mesh(&mut mesher, &mut model).key.tile, retiring);
    assert_eq!(wait_for_mesh(&mut mesher, &mut model).key.tile, center);
    assert!(model.distant.dirty.is_empty());
    mesher.reset();
    assert!(mesher.fallback.is_empty());
}

#[test]
fn guard_corner_precedes_closer_fine_fringe() {
    let mut model = Client3d::default();
    model.distant.view(1, [0, 0]);
    model.ready = true;
    let corner = DistantTileKey {
        origin: [-64, 64],
        stride: 1,
    };
    let fringe = DistantTileKey {
        origin: [80, 0],
        stride: 1,
    };
    for tile in [fringe, corner] {
        assert!(model.distant.insert(
            1,
            tile,
            1,
            vec![AIR; distant_tile_block_count(tile).unwrap()],
        ));
    }
    let mut mesher = Mesher::default();
    assert_eq!(wait_for_mesh(&mut mesher, &mut model).key.tile, corner);
    assert_eq!(wait_for_mesh(&mut mesher, &mut model).key.tile, fringe);
}

#[test]
fn ready_fine_mesh_yields_to_coarsening_then_is_generated_again() {
    let mut model = Client3d::default();
    model.distant.view(1, [0, 0]);
    model.ready = true;
    let fine = DistantTileKey {
        origin: [0, 0],
        stride: 1,
    };
    let coarse = model.distant.roots[0];
    assert!(model.distant.leaves.contains(&coarse));
    model.distant.insert(
        1,
        fine,
        1,
        vec![AIR; distant_tile_block_count(fine).unwrap()],
    );
    model.distant.insert(
        1,
        coarse,
        1,
        vec![AIR; distant_tile_block_count(coarse).unwrap()],
    );
    let mut mesher = Mesher::default();
    let deadline = std::time::Instant::now() + std::time::Duration::from_secs(5);
    loop {
        if let Some(key) = mesher.peek_key(&mut model, 1) {
            assert_eq!(key.tile, fine);
            break;
        }
        assert!(
            std::time::Instant::now() < deadline,
            "fine mesh did not become ready"
        );
        std::thread::sleep(std::time::Duration::from_millis(1));
    }
    let missing = model.distant.roots[1];
    assert!(!mesher.prioritize(&mut model, 1, missing));
    assert_eq!(mesher.peek_key(&mut model, 1).unwrap().tile, fine);
    assert!(mesher.prioritize(&mut model, 1, coarse));
    assert!(model.distant.dirty.contains(&fine));
    assert_eq!(wait_for_mesh(&mut mesher, &mut model).key.tile, coarse);
    assert!(model.distant.dirty.contains(&fine));
    assert!(!model.distant.dirty.contains(&coarse));
    assert_eq!(wait_for_mesh(&mut mesher, &mut model).key.tile, fine);
    assert!(!model.distant.dirty.contains(&fine));
}

#[test]
fn preferred_work_survives_retained_view_but_is_cleared_by_reset_or_generation() {
    let mut model = model_with_center();
    model.ready = false;
    let tile = CENTER;
    let mut mesher = Mesher::default();
    let key = mesher.pending_job(&model, 1, tile).unwrap().key;
    mesher.preferred = Some(key);
    model.distant.view(2, [1, 0]);
    mesher.pump(&mut model, 1); // Not ready: validate without submitting a job.
    assert_eq!(mesher.preferred, Some(key));
    mesher.pump(&mut model, 2);
    assert!(mesher.preferred.is_none());
    mesher.preferred = Some(key);
    mesher.reset();
    assert!(mesher.preferred.is_none());
    assert!(model.distant.dirty.contains(&tile));
}

#[test]
fn late_result_after_reset_releases_only_the_cancelled_job() {
    let mut model = model_with_center();
    let (mut mesher, jobs, replies) = controlled_worker();
    mesher.pump(&mut model, 1);
    let old = jobs.try_recv().unwrap();
    mesher.reset();
    mesher.reset();
    for _ in 0..2 {
        assert!(mesher.peek_key(&mut model, 1).is_none());
        assert!(mesher.in_flight());
        assert!(jobs.try_recv().is_err());
        assert_eq!(mesher.discarded, 0);
    }
    replies.try_send(Some(empty(old.key))).unwrap();
    assert!(mesher.take(&mut model, 1).is_none());
    let new = jobs.try_recv().unwrap();
    assert_eq!(new.key, old.key);
    assert_eq!(new.serial, old.serial + 2);
    assert_eq!(mesher.discarded, 1);
    assert!(model.distant.dirty.contains(&CENTER));
    replies.try_send(Some(empty(new.key))).unwrap();
    assert_eq!(mesher.take(&mut model, 1).unwrap().key, new.key);
    assert!(model.distant.dirty.is_empty());
    assert_eq!(mesher.discarded, 1);
}

#[test]
fn reused_tile_in_new_session_rejects_old_reply_and_preserves_ready_mesh() {
    let mut model = model_with_center();
    let (mut mesher, jobs, replies) = controlled_worker();
    mesher.pump(&mut model, 1);
    let old = jobs.try_recv().unwrap();
    let mut next = model_with_center();
    mesher.pump(&mut next, 2);
    assert!(matches!(mesher.slot, MeshSlot::Cancelling));
    replies.try_send(Some(empty(old.key))).unwrap();
    assert!(mesher.peek_key(&mut next, 2).is_none());
    let new = jobs.try_recv().unwrap();
    assert_eq!(
        new.key,
        Key {
            generation: 2,
            ..old.key
        }
    );
    assert_eq!(new.serial, old.serial + 1);
    assert!(next.distant.dirty.contains(&CENTER));
    replies.try_send(Some(empty(new.key))).unwrap();
    assert_eq!(mesher.peek_key(&mut next, 2), Some(new.key));
    // A stray reply cannot replace a valid result waiting for an upload.
    replies.try_send(Some(empty(old.key))).unwrap();
    assert_eq!(mesher.take(&mut next, 2).unwrap().key, new.key);
    assert_eq!(mesher.discarded, 2);
    assert!(next.distant.dirty.is_empty());
}

#[test]
fn missing_reply_payload_retries_but_empty_geometry_completes_after_view_change() {
    let mut model = model_with_center();
    let (mut mesher, jobs, replies) = controlled_worker();
    mesher.pump(&mut model, 1);
    let first = jobs.try_recv().unwrap();
    replies.try_send(None).unwrap();
    assert!(mesher.take(&mut model, 1).is_none());
    assert!(model.distant.dirty.contains(&CENTER));
    let retry = jobs.try_recv().unwrap();
    assert_eq!(first.key, retry.key);
    assert!(model.distant.view(2, [1, 0]));
    replies.try_send(Some(empty(retry.key))).unwrap();
    assert_eq!(mesher.peek_key(&mut model, 1), Some(retry.key));
    assert!(model.distant.dirty.contains(&CENTER));
    let taken = mesher.take(&mut model, 1).unwrap();
    assert_eq!(
        taken.key,
        Key {
            epoch: 2,
            ..retry.key
        }
    );
    assert_eq!(taken.mesh.vertex_count(), 0);
    assert_eq!(mesher.discarded, 1);
    assert!(model.distant.dirty.is_empty());
    assert!(mesher.take(&mut model, 1).is_none());
    assert!(jobs.try_recv().is_err());
}

#[test]
fn priority_retries_wrong_reply_then_yields_on_eviction() {
    let mut model = model_with_center();
    let coarse = model.distant.roots[0];
    assert!(model.distant.insert(
        1,
        coarse,
        1,
        vec![AIR; distant_tile_block_count(coarse).unwrap()]
    ));
    let (mut mesher, jobs, replies) = controlled_worker();
    mesher.pump(&mut model, 1);
    let fine = jobs.try_recv().unwrap();
    assert_eq!(fine.key.tile, CENTER);
    replies.try_send(Some(empty(fine.key))).unwrap();
    assert!(mesher.prioritize(&mut model, 1, coarse));
    let priority = jobs.try_recv().unwrap();
    assert_eq!(priority.key.tile, coarse);
    replies.try_send(Some(empty(fine.key))).unwrap();
    assert!(mesher.take(&mut model, 1).is_none());
    assert_eq!(jobs.try_recv().unwrap().key, priority.key);
    assert_eq!(model.distant.dirty.len(), 2);
    assert_eq!(mesher.discarded, 1);

    assert!(model.distant.view(2, [1000, 1000]));
    assert!(!model.distant.tiles.contains_key(&coarse));
    mesher.pump(&mut model, 1);
    assert!(mesher.preferred.is_none());
    assert!(matches!(mesher.slot, MeshSlot::Cancelling));
    assert!(model.distant.view(3, [0, 0]));
    for tile in [coarse, CENTER] {
        assert!(model.distant.insert(
            3,
            tile,
            1,
            vec![AIR; distant_tile_block_count(tile).unwrap()]
        ));
    }
    replies.try_send(Some(empty(priority.key))).unwrap();
    assert!(mesher.peek_key(&mut model, 1).is_none());
    assert_eq!(jobs.try_recv().unwrap().key.tile, CENTER);
    assert_eq!(model.distant.dirty.len(), 2);
    assert_eq!(mesher.discarded, 2);
}

#[test]
fn disconnected_worker_keeps_dirty_work_and_reports_failure_until_reset() {
    for disconnect_input in [true, false] {
        let mut model = model_with_center();
        let (mut mesher, jobs, replies) = controlled_worker();
        if disconnect_input {
            drop(jobs);
        } else {
            mesher.pump(&mut model, 1);
            assert!(mesher.in_flight());
            drop(replies);
        }
        assert!(mesher.take(&mut model, 1).is_none());
        assert_eq!(mesher.error(), Some("Distant mesher stopped unexpectedly"));
        assert!(model.distant.dirty.contains(&CENTER));
        assert_eq!(mesher.discarded, 0);
        mesher.reset();
        assert!(mesher.channels.is_none());
        assert!(mesher.error().is_none());
        assert!(!mesher.in_flight());
    }
}

#[test]
fn full_input_keeps_priority_only_while_both_revisions_match() {
    let mut model = model_with_center();
    let coarse = model.distant.roots[0];
    let blocks = vec![AIR; distant_tile_block_count(coarse).unwrap()];
    assert!(model.distant.insert(1, coarse, 1, blocks.clone()));
    let (mut mesher, jobs, replies) = controlled_worker();
    mesher.pump(&mut model, 1);
    let fine = jobs.try_recv().unwrap();
    replies.try_send(Some(empty(fine.key))).unwrap();
    // Hold the only input slot while a coarse replacement is requested.
    mesher.channels.as_ref().unwrap().tx.try_send(fine).unwrap();
    assert!(mesher.prioritize(&mut model, 1, coarse));
    assert!(!mesher.in_flight());
    assert_eq!(mesher.preferred.unwrap().tile, coarse);
    assert_eq!(model.distant.dirty.len(), 2);
    assert!(model.distant.insert(1, coarse, 2, blocks));
    let _ = jobs.try_recv().unwrap();
    mesher.pump(&mut model, 1);
    assert!(mesher.preferred.is_none());
    assert_eq!(jobs.try_recv().unwrap().key.tile, CENTER);
    assert_eq!(model.distant.dirty.len(), 2);
    assert_eq!(mesher.discarded, 0);
}
