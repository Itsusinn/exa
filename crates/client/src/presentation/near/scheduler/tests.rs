use super::*;
use exa_protocol::{ServerMessage, AIR, STONE, WATER};
use std::time::Duration;

const HERE: Origin = [-16, 0, -16];

fn change(model: &mut Model, origin: Origin, block: u8) {
    let mut blocks = vec![AIR; 4096];
    blocks[256 + 15 * 16 + 15] = block;
    model.apply(ServerMessage::Chunk3d { origin, blocks });
}

fn poll_dirty(near: &mut Near, model: &mut Model) {
    near.take_dirty(model, 0);
}

fn complete<S: From<SolidFaces> + Default + Send + 'static>(near: &mut Near<S>, model: &Model) {
    let start = Instant::now();
    loop {
        near.schedule(model, [-8., 8., -8.], std::iter::empty());
        assert!(near.error().is_none());
        if near.ready() > 0 && near.ready() == near.outstanding() {
            break;
        }
        assert!(start.elapsed() < Duration::from_secs(5));
        std::thread::sleep(Duration::from_millis(1));
    }
}

#[test]
fn failed_worker_can_restart_only_after_generation_change() {
    let mut near = Near::<SolidFaces> {
        generation: 1,
        worker: Worker::Failed("stopped".into()),
        ..Default::default()
    };
    near.reset(1);
    assert_eq!(near.error(), Some("stopped"));
    near.reset(2);
    assert!(matches!(near.worker, Worker::Dormant));
    let mut model = Model::default();
    let origin = [0, 0, 0];
    change(&mut model, origin, AIR);
    near.dirty(&model, origin);
    near.schedule(&model, [0.0; 3], std::iter::empty());
    assert!(matches!(near.worker, Worker::Running(_)));
    complete(&mut near, &model);
}

#[test]
fn completed_work_is_revoked_by_halo_unload_equipment_and_world_change() {
    let mut model = Model::default();
    let mut near = Near::<SolidFaces>::default();
    change(&mut model, HERE, STONE);
    poll_dirty(&mut near, &mut model);
    complete(&mut near, &model);
    change(&mut model, [0, 0, 0], STONE);
    assert!(model.dirty_chunks.contains(&HERE));
    poll_dirty(&mut near, &mut model);
    assert!(near.take(&model, 0).is_none());
    complete(&mut near, &model);
    assert_eq!(near.outstanding(), 2);
    model.equipment_geometry_revision += 1;
    assert!(near.take(&model, 0).is_none());
    assert_eq!((near.pending(), near.discarded), (2, 3));
    complete(&mut near, &model);
    model.apply(ServerMessage::UnloadColumn { column: [-1, -1] });
    change(&mut model, HERE, WATER);
    poll_dirty(&mut near, &mut model);
    assert!(near.take(&model, 0).is_none());
    complete(&mut near, &model);
    let fresh = near.take(&model, 0).unwrap();
    assert_eq!(fresh.origin, HERE);
    assert!(fresh.solid.faces.is_empty());
    assert_eq!(fresh.water.vertices.len(), 36);
    assert!(near.take(&model, 1).is_none());
    assert_eq!((near.pending(), near.outstanding(), near.air()), (0, 0, 0));
}

#[test]
fn empty_results_are_real_handoffs_and_only_unchanged_air_reuses_them() {
    let mut model = Model::default();
    let mut near = Near::<SolidFaces>::default();
    change(&mut model, HERE, AIR);
    poll_dirty(&mut near, &mut model);
    complete(&mut near, &model);
    let air = near.take(&model, 0).unwrap();
    assert!(air.solid.faces.is_empty() && !air.anchors_only);
    assert!(!near.dirty(&model, HERE));
    assert_eq!((near.pending(), near.reused), (0, 1));
    change(&mut model, HERE, STONE);
    poll_dirty(&mut near, &mut model);
    complete(&mut near, &model);
    assert_eq!(near.take(&model, 0).unwrap().solid.faces.len(), 6);
    assert_eq!(near.air(), 0);
}

#[test]
fn repeated_requests_are_coalesced_and_nearest_results_stay_bounded() {
    let mut model = Model::default();
    let mut near = Near::<SolidFaces>::default();
    for x in -3..=3 {
        for z in -3..=3 {
            for y in 0..8 {
                change(&mut model, [x * 16, y * 16, z * 16], AIR);
            }
        }
    }
    poll_dirty(&mut near, &mut model);
    for _ in 0..10 {
        near.dirty(&model, HERE);
        near.schedule(&model, [-8., 8., -8.], [HERE].into_iter());
    }
    assert_eq!(
        (near.pending(), near.submitted, near.outstanding()),
        (392, 2, 2)
    );
    complete(&mut near, &model);
    assert_eq!(near.take(&model, 0).unwrap().origin, HERE);
    assert_eq!(near.pending(), 391);
    near.reset(1);
    near.schedule(&model, [0.; 3], [HERE, HERE].into_iter());
    assert_eq!(near.outstanding(), 1);
    complete(&mut near, &model);
    assert!(near.take(&model, 1).unwrap().anchors_only);
}

#[test]
fn late_reply_after_same_key_reload_cannot_replace_new_water() {
    let (tx, rx) = mpsc::sync_channel(LIMIT);
    let mut near = Near::<SolidFaces> {
        worker: Worker::Running(tx),
        ..Default::default()
    };
    let mut model = Model::default();
    let submit = |near: &mut Near, model: &mut Model, block| {
        change(model, HERE, block);
        assert!(near.take_dirty(model, 0).contains(&HERE));
        near.schedule(model, [0.; 3], std::iter::empty());
        rx.try_recv().unwrap()
    };
    let old = submit(&mut near, &mut model, STONE);
    model.apply(ServerMessage::UnloadColumn { column: [-1, -1] });
    let new = submit(&mut near, &mut model, WATER);
    assert!(new.reply.try_send(build(&new)).is_ok());
    assert!(old.reply.try_send(build(&old)).is_err());
    let output = near.take(&model, 0).unwrap();
    assert_eq!(output.water.vertices.len(), 36);
    assert!(output.solid.tags.is_empty());
    assert_eq!((near.pending(), near.discarded), (0, 1));
    assert!(near.take(&model, 0).is_none());
}

#[test]
fn full_queue_retries_without_losing_dirty_keys_and_disconnect_releases_slots() {
    let (tx, rx) = mpsc::sync_channel(1);
    let mut near = Near::<SolidFaces> {
        worker: Worker::Running(tx),
        ..Default::default()
    };
    let mut model = Model::default();
    change(&mut model, HERE, STONE);
    change(&mut model, [0; 3], STONE);
    poll_dirty(&mut near, &mut model);
    near.schedule(&model, [0.; 3], std::iter::empty());
    assert_eq!((near.outstanding(), near.pending()), (1, 2));
    drop(rx.try_recv().unwrap());
    near.schedule(&model, [0.; 3], std::iter::empty());
    assert_eq!(near.outstanding(), 2);
    assert!(near.take(&model, 0).is_none());
    assert!(near.error().is_some());
    assert_eq!((near.outstanding(), near.discarded), (0, 2));
    assert_eq!(near.pending(), 2);
    near.reset(1);
    assert_eq!(near.pending(), 0);
    assert!(near.error().is_none());
}

#[test]
fn air_reloads_have_to_be_handed_off_even_at_the_same_origin() {
    let mut near = Near::<SolidFaces>::default();
    let mut model = Model::default();
    for _ in 0..2 {
        change(&mut model, HERE, AIR);
        assert!(near.take_dirty(&mut model, 0).contains(&HERE));
        complete(&mut near, &model);
        assert_eq!(near.air(), 0);
        let result = near.take(&model, 0).unwrap();
        assert!(!result.anchors_only && result.anchors.is_empty());
        assert!(result.solid.faces.is_empty() && result.water.vertices.is_empty());
        assert_eq!(near.air(), 1);
        model.apply(ServerMessage::UnloadColumn { column: [-1, -1] });
    }
    assert!(near.take_dirty(&mut model, 0).contains(&HERE));
    assert_eq!((near.air(), near.pending(), near.submitted), (0, 0, 2));
}

#[test]
fn fine_preview_rebuilds_border_lighting_without_hiding_or_retagging_faces() {
    use exa_protocol::{distant_tile_block_count, DistantTileKey};
    let mut near = Near::<SolidFaces>::default();
    let mut model = Model::default();
    change(&mut model, HERE, STONE);
    model.apply(ServerMessage::DistantView {
        epoch: 1,
        center: [-1, -1],
    });
    poll_dirty(&mut near, &mut model);
    complete(&mut near, &model);
    let key = DistantTileKey {
        origin: [0, -16],
        stride: 1,
    };
    model.apply(ServerMessage::DistantTile {
        epoch: 1,
        key,
        revision: 1,
        blocks: vec![STONE; distant_tile_block_count(key).unwrap()],
    });
    assert!(near.take_dirty(&mut model, 0).contains(&HERE));
    assert_eq!(near.discarded, 1);
    complete(&mut near, &model);
    let result = near.take(&model, 0).unwrap();
    assert_eq!(result.solid.tags, [STONE; 6]);
    assert_eq!(result.solid.faces.len(), 6);
    let top = result.solid.faces[3];
    assert_ne!(top.face_occlusion, 0);
    assert_ne!(top.bevel_mask, 15);
    assert_eq!(model.terrain.get([0, 1, -1]), 255);
}

#[test]
fn fully_occluded_solid_is_empty_but_cannot_reuse_an_air_handoff() {
    let mut near = Near::<SolidFaces>::default();
    let mut model = Model::default();
    for origin in [
        HERE,
        [-32, 0, -16],
        [0, 0, -16],
        [-16, 16, -16],
        [-16, 0, -32],
        [-16, 0, 0],
    ] {
        assert!(model.terrain.apply_chunk(origin, &[STONE; 4096]));
    }
    model.dirty_chunks.insert(HERE);
    poll_dirty(&mut near, &mut model);
    complete(&mut near, &model);
    let closed = near.take(&model, 0).unwrap();
    assert!(closed.solid.faces.is_empty() && !closed.anchors_only);
    assert_eq!((near.air(), near.pending()), (0, 0));
    change(&mut model, [0, 0, -16], AIR);
    assert!(near.take_dirty(&mut model, 0).contains(&HERE));
    complete(&mut near, &model);
    let open = near.take(&model, 0).unwrap();
    assert_eq!(open.origin, HERE);
    assert_eq!(open.solid.tags, [STONE; 256]);
    assert_eq!(open.solid.faces.len(), 256);
}

#[test]
fn worker_converts_solids_once_and_equipment_refresh_only_replaces_anchors() {
    use exa_protocol::{EquipmentKind, EquipmentSnapshot, GRASS};

    #[derive(Default)]
    struct Prepared(Option<std::thread::ThreadId>);
    impl From<SolidFaces> for Prepared {
        fn from(solid: SolidFaces) -> Self {
            assert!(!solid.faces.is_empty());
            assert_eq!(solid.faces.len(), solid.tags.len());
            Self(Some(std::thread::current().id()))
        }
    }

    let mut near = Near::<Prepared>::default();
    let mut model = Model::default();
    let mut blocks = vec![AIR; 4096];
    blocks[1024..1280].fill(GRASS);
    blocks[256] = WATER;
    model.apply(ServerMessage::Chunk3d {
        origin: HERE,
        blocks,
    });
    near.take_dirty(&mut model, 0);
    complete(&mut near, &model);
    let first = near.take(&model, 0).unwrap();
    assert_ne!(first.solid.0.unwrap(), std::thread::current().id());
    assert!(!first.water.vertices.is_empty());
    let grass = |anchors: Anchors| {
        anchors
            .into_groups()
            .find(|(name, _)| *name == "grass")
            .unwrap()
            .1
            .collect::<Vec<_>>()
    };
    let before = grass(first.anchors);
    let origin = before[0].map(|v| v.floor() as i32);
    assert_eq!(origin[1], 5);
    near.schedule(&model, [0.; 3], [HERE].into_iter());
    complete(&mut near, &model);
    model.apply(ServerMessage::EquipmentState {
        revision: 1,
        devices: vec![EquipmentSnapshot {
            id: 8,
            revision: 0,
            kind: EquipmentKind::Pipe,
            origin,
            axis: 1,
            contents: vec![],
            internal_energy_j: 0.0,
            enabled: false,
            unit_enabled: false,
            utility: None,
            opening: 1.0,
            pump_reversed: false,
            thermal: None,
            pipe_ends: None,
            tank_size: None,
            column_design: None,
            reading: None,
        }],
    });
    assert!(near.take_dirty(&mut model, 0).is_empty());
    assert_eq!((near.discarded, near.pending()), (1, 0));
    near.schedule(&model, [0.; 3], [HERE].into_iter());
    complete(&mut near, &model);
    let refresh = near.take(&model, 0).unwrap();
    assert!(refresh.anchors_only && refresh.solid.0.is_none());
    assert!(refresh.water.vertices.is_empty());
    assert!(!grass(refresh.anchors).contains(&before[0]));
}
