use super::*;
use exa_protocol::{ServerMessage, AIR, STONE, WATER};
use std::time::Duration;

const HERE: Origin = [-16, 0, -16];

fn anchor_groups(anchors: Anchors) -> Vec<(&'static str, Vec<[f32; 3]>)> {
    anchors
        .into_groups()
        .map(|(name, points)| (name, points.collect()))
        .collect()
}

#[test]
fn queued_mesh_keeps_only_the_requested_fine_tiles_and_original_sections() {
    use exa_protocol::{distant_tile_block_count, DistantTileKey, GRASS, ROAD_STEP};
    let mut model = Model::default();
    change(&mut model, HERE, STONE);
    model.terrain.set([-2, 1, -1], WATER);
    model.terrain.set([-5, 3, -6], ROAD_STEP);
    model.terrain.set([-16, 3, -16], GRASS);
    change(&mut model, [-48, 0, -16], STONE);
    assert!(model.distant.view(1, [-1, -1]));
    let wanted = DistantTileKey {
        origin: [0, -16],
        stride: 1,
    };
    let stale = DistantTileKey {
        origin: [-32, -16],
        stride: 1,
    };
    for key in [wanted, stale] {
        assert!(model.distant.insert(
            1,
            key,
            1,
            vec![STONE; distant_tile_block_count(key).unwrap()]
        ));
    }
    model.distant.desired.remove(&stale);
    let (tx, rx) = mpsc::sync_channel(LIMIT);
    let mut near = Near::<SolidFaces> {
        worker: Worker::Running(tx),
        ..Default::default()
    };
    near.dirty(&model, HERE);
    near.schedule(&model, [0.; 3], std::iter::empty());
    let job = rx.try_recv().unwrap();
    assert!(Arc::ptr_eq(
        job.input.terrain.center().unwrap(),
        &model.terrain.blocks[&HERE]
    ));
    assert_eq!(Arc::strong_count(&model.terrain.blocks[&[-48, 0, -16]]), 1);
    assert_eq!(Arc::strong_count(&model.distant.tiles[&wanted].blocks), 2);
    assert_eq!(Arc::strong_count(&model.distant.tiles[&stale].blocks), 1);
    let snapshot = presentation::terrain_snapshot(&model, HERE);
    assert_eq!(snapshot.distant.desired, [wanted].into());
    assert_eq!(snapshot.terrain.get([0, 1, -1]), 255);
    let (solid, water, anchors) = presentation::near::terrain_surfaces(&snapshot, HERE);
    assert!(!water.vertices.is_empty());
    assert!(solid.tags.contains(&255));
    assert!(solid
        .faces
        .iter()
        .any(|f| f.cell == [-1, 1, -1] && f.face_occlusion != 0));
    model.terrain.set([-1, 1, -1], AIR);
    change(&mut model, [0, 0, -16], AIR);
    model.distant.tiles.clear();
    drop(snapshot);
    let output = build(&job);
    assert_eq!(output.solid.tags, solid.tags);
    assert_eq!(output.solid.faces.len(), solid.faces.len());
    for (a, b) in output.solid.faces.iter().zip(solid.faces) {
        assert_eq!(a.cell, b.cell);
        assert_eq!(a.block, b.block);
        assert_eq!(a.side, b.side);
        assert_eq!(a.part, b.part);
        assert_eq!(a.face_occlusion, b.face_occlusion);
        assert_eq!(a.bevel_mask, b.bevel_mask);
    }
    assert_eq!(output.water.vertices.len(), water.vertices.len());
    for (a, b) in output.water.vertices.iter().zip(water.vertices) {
        assert_eq!(a.position, b.position);
        assert_eq!(a.normal, b.normal);
        assert_eq!(a.uv, b.uv);
        assert_eq!(a.color, b.color);
        assert_eq!(a.pattern, b.pattern);
        assert_eq!(a.occlusion, b.occlusion);
        assert_eq!(a.face_occlusion, b.face_occlusion);
        assert_eq!(a.bevel_mask, b.bevel_mask);
    }
    assert_eq!(anchor_groups(output.anchors), anchor_groups(anchors));
}

#[test]
fn anchor_refresh_keeps_cross_column_tank_and_canopy_after_unload() {
    use exa_protocol::{EquipmentKind, TankSize, GRASS, LEAVES};
    use exa_simulation::equipment::{routed_pipe, Placement, WorldHit};
    let mut model = Model::default();
    for origin in [HERE, [-16, 16, -16]] {
        assert!(model.terrain.apply_chunk(origin, &[AIR; 4096]));
    }
    for x in -16..0 {
        for z in -16..0 {
            model.terrain.set([x, 12, z], GRASS);
            if x >= -8 {
                model.terrain.set([x, 21, z], LEAVES);
            }
        }
    }
    let before = anchor_groups(presentation::near::terrain_surfaces(&model, HERE).2);
    let tank = Placement {
        kind: EquipmentKind::Tank,
        axis: 0,
        tank_size: Some(TankSize {
            diameter: 6,
            height: 6,
        }),
        column_design: None,
    }
    .at(
        WorldHit {
            position: [-18, 12, -14],
            normal: [0, 1, 0],
            equipment: None,
            distance: 1.,
        },
        1,
        1,
    );
    model.terrain.equipment.insert(1, tank);
    model
        .terrain
        .equipment
        .insert(2, routed_pipe([-4, 33, -4], [0, 1], 2, 1));
    let snapshot = presentation::terrain_snapshot(&model, HERE);
    assert_eq!(snapshot.terrain.equipment.len(), 2);
    let expected = anchor_groups(presentation::near::terrain_surfaces(&snapshot, HERE).2);
    assert!(expected.iter().any(|(name, _)| *name == "litter"));
    let blocked = |point: &&[f32; 3]| {
        let cell = point.map(|v| v.floor() as i32);
        model.terrain.equipment.at_cell(cell).next().is_some()
    };
    let count = |groups: &[(&str, Vec<[f32; 3]>)]| {
        groups.iter().flat_map(|(_, v)| v).filter(blocked).count()
    };
    assert!(count(&before) > 0);
    assert_eq!(count(&expected), 0);
    let (tx, rx) = mpsc::sync_channel(LIMIT);
    let mut near = Near::<SolidFaces> {
        worker: Worker::Running(tx),
        ..Default::default()
    };
    near.schedule(&model, [0.; 3], [HERE].into_iter());
    let job = rx.try_recv().unwrap();
    assert_eq!(job.input.devices.len(), 1);
    model.terrain.equipment.clear();
    model.terrain.unload_column([-1, -1]);
    let output = build(&job);
    assert!(output.anchors_only);
    assert!(output.solid.faces.is_empty() && output.solid.tags.is_empty());
    assert!(output.water.vertices.is_empty());
    assert_eq!(anchor_groups(output.anchors), expected);
}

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
fn worker_matches_loaded_faces_at_world_corners_without_inventing_air_above() {
    use exa_protocol::{GRASS, WORLD_HEIGHT, WORLD_LIMIT};
    let mut model = Model::default();
    let mut near = Near::<SolidFaces>::default();
    for x in [-WORLD_LIMIT, WORLD_LIMIT - 16] {
        for z in [-WORLD_LIMIT, WORLD_LIMIT - 16] {
            let origin = [x, WORLD_HEIGHT - 16, z];
            let mut blocks = vec![AIR; 4096];
            blocks[3840..].fill(GRASS);
            model.apply(ServerMessage::Chunk3d { origin, blocks });
            poll_dirty(&mut near, &mut model);
            complete(&mut near, &model);
            let result = near.take(&model, 0).unwrap();
            let (solid, _, anchors) = presentation::near::terrain_surfaces(&model, origin);
            assert_eq!(result.origin, origin);
            assert_eq!(result.solid.tags, solid.tags);
            assert_eq!(result.solid.faces.len(), 2 * 256 + 4 * 16);
            assert!(result.anchors.is_empty() && anchors.is_empty());
        }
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
