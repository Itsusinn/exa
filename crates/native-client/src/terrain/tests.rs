use super::upload::{on_border, BUDGET};
use super::*;
use crate::{Destination, Host};
use exa_protocol::{distant_tile_block_count, DistantTileKey as Tile, ServerMessage, AIR, STONE};
use std::{thread, time::Duration};

mod guard;
mod live;
mod pressure;

fn column(m: &mut Model, x: i32, z: i32) {
    for y in 0..8 {
        m.apply(ServerMessage::Chunk3d {
            origin: [x * 16, y * 16, z * 16],
            blocks: vec![AIR; 4096],
        });
    }
}

fn tile(m: &mut Model, key: Tile, revision: u64, block: u8) {
    let mut blocks = vec![AIR; distant_tile_block_count(key).unwrap()];
    blocks[0] = block;
    assert!(m.distant.insert(m.distant.epoch, key, revision, blocks));
}

// Pass fixed volumes through production Session scheduling, CPU meshing and Display.
// No server connection. Callbacks accept CPU data only.
fn fixture(center: [i32; 2]) -> (Terrain, Session) {
    let mut s = Session::default();
    s.disconnect();
    s.model.ready = true;
    assert!(s.model.distant.view(1, center));
    (Terrain::default(), s)
}

fn wait(
    t: &mut Terrain,
    s: &mut Session,
    mut upload: impl FnMut(Ticket, &Geometry) -> bool,
    mut done: impl FnMut(&Frame<'_>) -> bool,
) {
    let end = Instant::now() + Duration::from_secs(60);
    loop {
        s.tick();
        let f = t.update(s, &mut upload).unwrap();
        assert!(f.attempts <= 2);
        assert_eq!((f.near_error, f.far_error), (None, None));
        if done(&f) {
            break;
        }
        assert!(Instant::now() < end, "{:?} {:?}", f.work, f.coverage());
        thread::sleep(Duration::from_millis(1));
    }
}

fn drain(t: &mut Terrain, s: &mut Session) {
    wait(
        t,
        s,
        |_, _| true,
        |f| f.work == Work::default() && f.scene.staged.is_empty(),
    );
}

#[test]
fn capture_tracks_uploaded_and_loaded_sections_separately() {
    let (mut terrain, mut session) = fixture([0, 0]);
    column(&mut session.model, 0, 0);
    let frame = terrain.update(&mut session, |_, _| false).unwrap();
    let report = frame.capture_distant();
    assert_eq!(report["loaded_sections"], 8);
    assert_eq!(report["near_current"], 0);
    assert_eq!(report["full"], false);
    assert_eq!(report["coverage_ratio"], 0.0);
    drain(&mut terrain, &mut session);
    let frame = terrain.update(&mut session, |_, _| true).unwrap();
    let report = frame.capture_distant();
    assert_eq!(report["near_current"], 8);
    assert_eq!(report["in_flight"], 0);
    assert_eq!(report["ready"], 0);
    assert_eq!(report["full"], false);
}

#[test]
fn moving_west_retires_near_until_empty_fine_mesh_is_confirmed() {
    let (mut t, mut s) = fixture([-3, 0]);
    // The predicted body remains at the origin while only the authoritative centre crosses the western boundary.
    column(&mut s.model, 0, 0);
    let mut blocks = vec![AIR; 4096];
    blocks[0] = STONE;
    s.model.apply(ServerMessage::Chunk3d {
        origin: [0; 3],
        blocks,
    });
    drain(&mut t, &mut s);
    let visible = t.display.near()[&[0; 3]].ticket;
    assert!(s.model.distant.view(2, [-4, 0]));
    let f = t.update(&mut s, |_, _| unreachable!()).unwrap();
    assert_eq!(f.changes.unloaded.len(), 8);
    assert_eq!(f.changes.released.len(), 7);
    assert_eq!(f.visible().next().unwrap().ticket, visible);
    assert!(f.section_cells(visible).is_none());
    let fine = Tile {
        origin: [0, 0],
        stride: 1,
    };
    tile(&mut s.model, fine, 1, AIR);
    wait(&mut t, &mut s, |_, _| false, |f| f.attempts == 1);
    assert_eq!(t.display.fallback()[0].ticket, visible);
    let f = t.update(&mut s, |_, _| true).unwrap();
    assert!(f.changes.released.contains(&visible));
    assert!(f.scene.display.cut().far.contains(&fine));
    // The view returns first without resent chunks. Hand off former air sections again.
    assert!(s.model.distant.view(3, [-3, 0]));
    drain(&mut t, &mut s);
    assert_eq!(t.display.near().len(), 8);
    assert_ne!(t.display.near()[&[0; 3]].ticket, visible);
    assert!(t.display.cut().far.is_empty());
}

#[test]
fn demo_upload_failure_device_loss_and_disconnect() {
    let mut h = Host::default();
    h.enter(Destination::Demo);
    let mut seen = BTreeSet::new();
    let mut anchors_seen = false;
    for run in 0..2 {
        let deadline = Instant::now() + Duration::from_secs(15);
        let mut failed = None;
        loop {
            h.tick(0., None);
            let f = h
                .update_terrain(|ticket, geometry| {
                    let Geometry::Near { solid, anchors, .. } = geometry else {
                        panic!("roaming permits near terrain uploads only");
                    };
                    assert_eq!(solid.faces.len(), solid.tags.len());
                    anchors_seen |= !anchors.is_empty();
                    if failed.is_none() {
                        failed = Some(ticket);
                        return false;
                    }
                    if seen.is_empty() {
                        assert_eq!(Some(ticket), failed);
                    }
                    assert!(seen.insert(ticket));
                    true
                })
                .unwrap();
            assert!(f.coverage().is_none());
            assert_eq!(f.near_current(), seen.len());
            assert_eq!(
                f.destination_ready(),
                seen.len() == 128 && f.work.near_pending == 0
            );
            if seen.len() == 128 {
                assert_eq!(f.near_columns(), 16);
                assert_eq!(f.visible().filter(|r| r.vertices != 0).count(), 16);
                assert_eq!(f.work, Work::default());
                break;
            }
            assert!(Instant::now() < deadline);
            thread::sleep(Duration::from_millis(1));
        }
        if run == 0 {
            seen.clear();
            h.terrain_device_lost();
        }
    }
    assert!(anchors_seen);
    h.disconnect();
    let f = h.update_terrain(|_, _| unreachable!()).unwrap();
    assert!(!f.destination_ready());
    assert_eq!(f.changes.released, seen);
    assert_eq!(f.visible().count(), 0);
}

#[test]
fn destination_requires_matching_columns_and_current_content() {
    let (mut t, mut s) = fixture([-1, -1]);
    s.model.body.position = [-0.5, 7., -0.5];
    for x in -4..=2 {
        for z in -4..=2 {
            column(&mut s.model, x, z);
        }
    }
    drain(&mut t, &mut s);
    let empty = t.update(&mut s, |_, _| unreachable!()).unwrap();
    assert_eq!(empty.near_current(), 392);
    assert!(!empty.destination_ready());
    let origin = [-16, 0, -16];
    let previous = empty
        .near_sections()
        .find(|r| matches!(r.ticket,Ticket::Near{origin:p,..} if p==origin))
        .unwrap()
        .ticket;
    assert_eq!(empty.section_cells(previous), Some(vec![AIR; 4096]));
    let mut blocks = vec![AIR; 4096];
    blocks[0] = STONE;
    s.model.apply(ServerMessage::Chunk3d {
        origin,
        blocks: blocks.clone(),
    });
    let stale = t.update(&mut s, |_, _| false).unwrap();
    assert!(!stale.destination_ready() && stale.section_cells(previous).is_none());
    drain(&mut t, &mut s);
    let ready = t.update(&mut s, |_, _| unreachable!()).unwrap();
    assert!(ready.destination_ready() && ready.section_cells(previous).is_none());
    let next = ready.scene.display.near()[&origin].ticket;
    assert_eq!(ready.section_cells(next), Some(blocks));
    s.model.body.position[0] = 0.;
    let old_cut = t.update(&mut s, |_, _| unreachable!()).unwrap();
    assert_eq!(old_cut.near_current(), 392);
    assert!(!old_cut.destination_ready());
    s.model.body.position = [-16., 80., -16.];
    assert!(t
        .update(&mut s, |_, _| unreachable!())
        .unwrap()
        .destination_ready());
}

#[test]
fn destination_only_requires_in_world_columns_at_the_border() {
    use exa_protocol::{valid_column, CHUNK_EDGE, SECTIONS_PER_COLUMN, VIEW_RADIUS, WORLD_LIMIT};

    let edge = WORLD_LIMIT / CHUNK_EDGE;
    for (center, expected) in [
        ([-edge, edge - 1], 16),
        ([edge - 1, -edge + 1], 20),
        ([0, -edge], 28),
    ] {
        let (mut terrain, mut session) = fixture(center);
        let [x, z] = center;
        let feet = [
            (x * CHUNK_EDGE) as f32 + 1.,
            4.,
            (z * CHUNK_EDGE) as f32 + 1.,
        ];
        session.model.body.position = feet;
        for dx in -VIEW_RADIUS..=VIEW_RADIUS {
            for dz in -VIEW_RADIUS..=VIEW_RADIUS {
                if valid_column([x + dx, z + dz]) {
                    column(&mut session.model, x + dx, z + dz);
                }
            }
        }
        let mut blocks = vec![AIR; 4096];
        blocks[0] = STONE;
        session.model.apply(ServerMessage::Chunk3d {
            origin: [x * CHUNK_EDGE, 0, z * CHUNK_EDGE],
            blocks,
        });
        drain(&mut terrain, &mut session);
        let frame = terrain.update(&mut session, |_, _| unreachable!()).unwrap();
        assert_eq!(frame.near_columns(), expected);
        assert_eq!(frame.near_current(), expected * SECTIONS_PER_COLUMN);
        assert!(frame.destination_ready(), "center {center:?}");

        // No view can be complete for out-of-world feet or after losing one column.
        session.model.body.position[0] = WORLD_LIMIT as f32;
        assert!(!terrain
            .update(&mut session, |_, _| unreachable!())
            .unwrap()
            .destination_ready());
        session.model.body.position = feet;
        session.model.apply(ServerMessage::UnloadColumn {
            column: [x - x.signum(), z - z.signum()],
        });
        drain(&mut terrain, &mut session);
        let partial = terrain.update(&mut session, |_, _| unreachable!()).unwrap();
        assert_eq!(partial.near_current(), (expected - 1) * SECTIONS_PER_COLUMN);
        assert!(!partial.destination_ready());
    }
}

#[test]
fn complete_negative_forest_uses_real_meshers() {
    let (mut t, mut s) = fixture([-12, 0]);
    for x in -15..=-9 {
        for z in -3..=3 {
            column(&mut s.model, x, z);
        }
    }
    let desired = s.model.distant.desired.clone();
    assert_eq!(desired.len(), 581);
    for &k in &desired {
        tile(&mut s.model, k, 1, STONE);
    }
    let mut uploaded = BTreeSet::new();
    wait(
        &mut t,
        &mut s,
        |ticket, data| {
            assert!(uploaded.insert(ticket));
            match data {
                Geometry::Far { .. } => assert_eq!(data.vertices(), 36),
                Geometry::Near { .. } => assert_eq!(data.vertices(), 0),
                _ => unreachable!(),
            }
            true
        },
        |f| {
            if f.work != Work::default() {
                return false;
            }
            let r = f.coverage().unwrap();
            assert_eq!((r.near_current, r.guard_current), (392, 81));
            assert_eq!((r.roots_total, r.roots_covered), (81, 81));
            assert_eq!((r.received, r.uploaded, r.outdated), (581, 581, 0));
            assert_eq!(r.covered_columns, 81 * 1024);
            assert_eq!(r.level, Some(Coverage::Full));
            true
        },
    );
    assert_eq!(uploaded.len(), 392 + 581);
    assert_eq!(t.display.cut().near_columns.len(), 49);
    let cut = t.display.cut();
    assert_eq!(cut.far, &s.model.distant.leaves - &cut.near_columns);
    let idle = t.update(&mut s, |_, _| unreachable!()).unwrap();
    assert_eq!(idle.attempts, 0);
}

#[test]
fn partial_children_retain_parent_even_for_empty_results() {
    let (mut t, mut s) = fixture([0, 0]);
    let parent = Tile {
        origin: [512, 0],
        stride: 32,
    };
    tile(&mut s.model, parent, 1, STONE);
    drain(&mut t, &mut s);
    let children = parent.children().unwrap();
    for (i, k) in children.into_iter().enumerate() {
        tile(&mut s.model, k, 1, AIR);
        drain(&mut t, &mut s);
        if i < 3 {
            assert_eq!(t.display.cut().far, BTreeSet::from([parent]));
        }
    }
    assert_eq!(t.display.cut().far, BTreeSet::from(children));
    assert!(t.display.visible().all(|r| r.vertices == 0));
}

#[test]
fn failed_far_retags_then_edit_cancels_and_teleport_releases() {
    let (mut t, mut s) = fixture([0, 0]);
    let k = Tile {
        origin: [-16, 0],
        stride: 1,
    };
    tile(&mut s.model, k, 1, STONE);
    wait(&mut t, &mut s, |_, _| false, |f| f.attempts == 1);
    let old = *t.staged.keys().next().unwrap();
    assert!(s.model.distant.view(2, [-1, 0]));
    let f = t.update(&mut s, |_, _| false).unwrap();
    let tagged = f.changes.retagged[&old];
    assert_ne!(tagged, old);
    assert_eq!(f.visible().count(), 0);
    tile(&mut s.model, k, 2, AIR);
    let f = t.update(&mut s, |_, data| data.vertices() == 0).unwrap();
    assert_eq!(f.changes.cancelled, BTreeSet::from([tagged]));
    drain(&mut t, &mut s);
    let current = t.display.far()[&k];
    assert_eq!(current.vertices, 0);
    assert_ne!(current.ticket, tagged);
    assert!(s.model.distant.view(3, [-500, 0]));
    let f = t.update(&mut s, |_, _| unreachable!()).unwrap();
    assert_eq!(f.changes.released, BTreeSet::from([current.ticket]));
    assert_eq!(f.coverage().unwrap().roots_covered, 0);
    assert!(f.scene.staged.is_empty());
}

#[test]
fn failed_eighth_section_keeps_far_and_same_origin_reload_revokes_ticket() {
    let (mut t, mut s) = fixture([-1, 0]);
    let key = Tile {
        origin: [-16, 0],
        stride: 1,
    };
    tile(&mut s.model, key, 1, STONE);
    drain(&mut t, &mut s);
    column(&mut s.model, -1, 0);
    let mut accepted = 0;
    wait(
        &mut t,
        &mut s,
        |_, _| {
            accepted += 1;
            accepted < 8
        },
        |f| {
            assert!(f.scene.display.cut().far.contains(&key));
            f.near_current() == 7 && !f.scene.staged.is_empty()
        },
    );
    let old = *t.staged.keys().next().unwrap();
    s.model
        .apply(ServerMessage::UnloadColumn { column: [-1, 0] });
    column(&mut s.model, -1, 0);
    let f = t.update(&mut s, |_, _| false).unwrap();
    assert!(f.changes.cancelled.contains(&old));
    drain(&mut t, &mut s);
    assert!(t.display.cut().far.is_empty());
    assert_eq!(t.display.cut().near.len(), 8);
    assert!(t.display.visible().all(|r| r.ticket != old));
}

#[test]
fn seam_edit_rebuilds_both_sides_and_unload_falls_back_until_timeout() {
    let (mut t, mut s) = fixture([-1, 0]);
    let origin = [-16, 0, 0];
    let mut blocks = vec![AIR; 4096];
    blocks[15] = STONE;
    s.model.apply(ServerMessage::Chunk3d { origin, blocks });
    drain(&mut t, &mut s);
    let old = t.display.near()[&origin].ticket;
    let mut blocks = vec![AIR; 4096];
    blocks[0] = exa_protocol::WATER;
    s.model.apply(ServerMessage::Chunk3d {
        origin: [0; 3],
        blocks,
    });
    let mut seen = 0;
    wait(
        &mut t,
        &mut s,
        |ticket, data| {
            let Geometry::Near { solid, water, .. } = data else {
                unreachable!()
            };
            assert_ne!(ticket, old);
            if solid.faces.is_empty() {
                assert!(!water.vertices.is_empty());
            } else {
                // No bottom face at y=0. Mark horizontal water adjacency on all five other faces.
                assert_eq!(solid.tags, vec![STONE | 32; 5]);
            }
            seen += 1;
            true
        },
        |f| f.work == Work::default(),
    );
    assert_eq!(seen, 2);
    s.model
        .apply(ServerMessage::UnloadColumn { column: [-1, 0] });
    let f = t.update(&mut s, |_, _| false).unwrap();
    let fallback = f.scene.display.fallback()[0].ticket;
    assert!(f.changes.unloaded.contains(&fallback));
    assert!(!f.changes.released.contains(&fallback));
    assert!(!f.anchors_visible(fallback));
    t.start = Some(Instant::now() - Duration::from_secs(4));
    let f = t.update(&mut s, |_, _| false).unwrap();
    assert!(f.changes.released.contains(&fallback));
    assert_eq!(f.coverage().unwrap().expired, 1);
}

#[test]
fn equipment_refresh_updates_only_anchors_and_retries_failure() {
    use exa_protocol::{Equipment, EquipmentKind};
    let (mut t, mut s) = fixture([-1, 0]);
    let mut blocks = vec![AIR; 4096];
    blocks[..256].fill(exa_protocol::GRASS);
    s.model.apply(ServerMessage::Chunk3d {
        origin: [-16, 0, 0],
        blocks,
    });
    drain(&mut t, &mut s);
    let resident = t.display.visible().next().unwrap().ticket;
    let device = Equipment {
        id: 1,
        revision: 1,
        kind: EquipmentKind::Tank,
        origin: [-1, 1, 0],
        axis: 0,
        contents: vec![],
        internal_energy_j: 0.,
        enabled: false,
        unit_enabled: false,
        utility: None,
        opening: 1.,
        pump_reversed: false,
        pipe_ends: None,
        tank_size: None,
        column_design: None,
        thermal: None,
        reading: None,
    };
    s.model.apply(ServerMessage::EquipmentState {
        revision: 1,
        devices: vec![device.into()],
    });
    assert_eq!(s.model.equipment_geometry_revision, 1);
    wait(
        &mut t,
        &mut s,
        |ticket, data| {
            assert_eq!(ticket, resident);
            assert!(matches!(data, Geometry::Anchors(_)));
            false
        },
        |f| {
            assert!(!f.anchors_visible(resident));
            f.attempts == 1
        },
    );
    let f = t.update(&mut s, |_, _| true).unwrap();
    assert_eq!(f.attempts, 1);
    assert!(f.anchors_visible(resident));
    assert!(f.changes.installed.is_empty() && f.changes.released.is_empty());
}

#[test]
fn soft_budget_stops_second_upload_and_reconnect_revokes_waiting_data() {
    let (mut t, mut s) = fixture([-1, 0]);
    column(&mut s.model, -1, 0);
    wait(
        &mut t,
        &mut s,
        |_, _| {
            thread::sleep(BUDGET + Duration::from_millis(1));
            true
        },
        |f| f.near_current() > 0,
    );
    assert_eq!(t.display.near().len(), 1);
    wait(&mut t, &mut s, |_, _| false, |f| f.attempts == 1);
    let stale = *t.staged.keys().next().unwrap();
    s.disconnect();
    s.model.ready = true;
    assert!(s.model.distant.view(1, [-1, 0]));
    column(&mut s.model, -1, 0);
    let f = t.update(&mut s, |_, _| false).unwrap();
    assert_eq!(f.changes.cancelled, BTreeSet::from([stale]));
    assert_eq!(f.changes.released.len(), 1);
    drain(&mut t, &mut s);
    assert_eq!(t.display.near().len(), 8);
    assert!(!t.staged.contains_key(&stale));
}

#[test]
fn rejected_near_charges_one_attempt_without_refilling_the_queue() {
    let (mut t, mut s) = fixture([0, 0]);
    column(&mut s.model, 0, 0);
    let fine = Tile {
        origin: [0, 0],
        stride: 1,
    };
    tile(&mut s.model, fine, 1, AIR);
    wait(&mut t, &mut s, |_, _| false, |f| f.scene.staged.len() == 2);
    let near = *t
        .staged
        .keys()
        .find(|t| matches!(t, Ticket::Near { .. }))
        .unwrap();
    let far = *t
        .staged
        .keys()
        .find(|t| matches!(t, Ticket::Far { .. }))
        .unwrap();
    let scheduled = t.near.submitted;
    for (elapsed, expected) in [
        (Duration::MAX, vec![near]),
        (Duration::from_millis(2), vec![near]),
        (Duration::from_nanos(1_999_999), vec![near, far]),
    ] {
        let mut sent = Vec::new();
        let mut changes = t.sync(&mut s, 0).unwrap();
        let batch = t.upload_frame(
            &mut s,
            || elapsed,
            |ticket, data| {
                assert_eq!(data.vertices(), 0);
                sent.push(ticket);
                ticket == far
            },
        );
        let attempts = batch.complete(&mut t, &mut changes, 0);
        let frame = t.frame(&s, changes, attempts);
        assert_eq!(sent, expected);
        assert_eq!(frame.attempts, sent.len());
        assert_eq!(frame.changes.installed, expected[1..]);
        assert_eq!(frame.work.near_pending, 8);
        assert_eq!(frame.work.in_flight, 1);
        assert_eq!(t.near.submitted, scheduled);
        assert!(t.staged.contains_key(&near));
    }
    drain(&mut t, &mut s);
    assert!(t.display.near().values().any(|r| r.ticket == near));
    assert_eq!(t.display.far()[&fine].ticket, far);
}

#[test]
fn far_only_retry_runs_once_even_with_zero_or_exhausted_time() {
    let (mut t, mut s) = fixture([0, 0]);
    let fine = Tile {
        origin: [0, 0],
        stride: 1,
    };
    tile(&mut s.model, fine, 1, AIR);
    wait(&mut t, &mut s, |_, _| false, |f| f.attempts == 1);
    let retry = *t.staged.keys().next().unwrap();
    for (elapsed, accept) in [(Duration::ZERO, false), (Duration::MAX, true)] {
        let mut changes = t.sync(&mut s, 0).unwrap();
        let batch = t.upload_frame(
            &mut s,
            || elapsed,
            |ticket, _| {
                assert_eq!(ticket, retry);
                accept
            },
        );
        assert_eq!(batch.complete(&mut t, &mut changes, 0), 1);
        assert_eq!(t.staged.contains_key(&retry), !accept);
        assert_eq!(t.display.far().contains_key(&fine), accept);
    }
}

#[test]
fn fallback_reserves_the_second_attempt_for_an_interior_tile() {
    let (mut t, mut s) = fixture([0, 0]);
    s.model.apply(ServerMessage::Chunk3d {
        origin: [0; 3],
        blocks: vec![STONE; 4096],
    });
    drain(&mut t, &mut s);
    let retired = t.display.near()[&[0; 3]].ticket;
    s.model
        .apply(ServerMessage::UnloadColumn { column: [0, 0] });
    column(&mut s.model, 1, 0);
    let fine = Tile {
        origin: [0, 0],
        stride: 1,
    };
    tile(&mut s.model, fine, 1, AIR);
    wait(
        &mut t,
        &mut s,
        |_, _| false,
        |f| f.scene.staged.len() == 2 && f.scene.near.ready() > 0,
    );
    assert_eq!(t.display.fallback()[0].ticket, retired);
    let mut changes = t.sync(&mut s, 0).unwrap();
    let batch = t.upload_frame(&mut s, || Duration::ZERO, |_, _| true);
    assert_eq!(batch.complete(&mut t, &mut changes, 0), 2);
    assert!(matches!(changes.installed.as_slice(),
        [Ticket::Near { .. }, Ticket::Far { tile, .. }] if *tile == fine));
    assert!(changes.released.contains(&retired));
    assert!(t.display.fallback().is_empty());
}

#[test]
fn oversized_far_result_preserves_same_frame_near_install_and_release() {
    use exa_render_replay::coverage::MAX_COARSE_VERTICES;
    let (mut t, mut s) = fixture([0, 0]);
    let origin = [0; 3];
    s.model.apply(ServerMessage::Chunk3d {
        origin,
        blocks: vec![STONE; 4096],
    });
    drain(&mut t, &mut s);
    let old = t.display.near()[&origin].ticket;
    s.model.apply(ServerMessage::Chunk3d {
        origin,
        blocks: vec![AIR; 4096],
    });
    wait(&mut t, &mut s, |_, _| false, |f| f.attempts == 1);
    let replacement = t.display.near_targets()[&origin];
    let coarse = Tile {
        origin: [512, 0],
        stride: 32,
    };
    tile(&mut s.model, coarse, 1, AIR);
    let mut changes = t.sync(&mut s, 0).unwrap();
    let deadline = Instant::now() + Duration::from_secs(10);
    let mut result = loop {
        if let Some(result) = s.distant_mesher.take(&mut s.model, s.generation) {
            break result;
        }
        assert!(Instant::now() < deadline);
        thread::sleep(Duration::from_millis(1));
    };
    // Inject a malformed CPU result between the near callback and display completion.
    let batch = t.upload_frame(
        &mut s,
        || Duration::ZERO,
        |ticket, data| {
            assert_eq!(ticket, replacement);
            assert_eq!(data.vertices(), 0);
            true
        },
    );
    let solid = &mut result.mesh.solid;
    solid.block_face([0.; 3], [1.; 3], 0, [0.; 3], 0);
    solid
        .vertices
        .resize(MAX_COARSE_VERTICES + 1, solid.vertices[0]);
    assert!(t.stage_far(result).is_none());
    let attempts = batch.complete(&mut t, &mut changes, 0);
    let frame = t.frame(&s, changes, attempts);
    assert_eq!(frame.far_error, Some("distant mesh exceeds vertex limit"));
    assert_eq!(frame.attempts, 1);
    assert_eq!(frame.changes.installed, [replacement]);
    assert_eq!(frame.changes.released, BTreeSet::from([old]));
    assert_eq!(frame.work, Work::default());
    assert!(t.staged.is_empty() && t.display.ready().is_empty());
}
