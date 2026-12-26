use super::*;
use exa_protocol::{ServerMessage, AIR, CHEST, DIRT, GRASS, ICE, MOSS_STONE, STONE, WATER};

#[test]
fn anchor_refresh_tracks_the_sections_that_capture_moved_or_removed_equipment() {
    use exa_simulation::equipment::routed_pipe;
    let mut model = Model::default();
    let mut occlusion = AnchorOcclusion::default();
    let mut refresh = BTreeSet::new();
    let mut previous = BTreeSet::new();
    let mut old_position = None;
    for (revision, position, affected) in [
        (1, Some([-1, 15, 0]), 8),
        (2, Some([-1, 15, 0]), 8),
        (3, Some([22, 22, 22]), 1),
        (4, Some([23, 22, 22]), 1),
        (5, None, 0),
    ] {
        model.terrain.equipment.clear();
        if let Some(p) = position {
            model
                .terrain
                .equipment
                .insert(1, routed_pipe(p, [0, 1], 1, revision));
        }
        let mut captured = BTreeSet::new();
        for x in [-16, 0, 16] {
            for y in [0, 16] {
                for z in [-16, 0, 16] {
                    let origin = [x, y, z];
                    if !SurfaceInput::capture(&model, origin).devices.is_empty() {
                        captured.insert(origin);
                    }
                }
            }
        }
        assert_eq!(captured.len(), affected);
        refresh.clear();
        occlusion.update(&model, &mut refresh);
        if old_position == position {
            assert!(refresh.is_empty());
        } else {
            assert_eq!(refresh, previous.union(&captured).copied().collect());
        }
        old_position = position;
        previous = captured;
    }
}

#[test]
fn signed_section_tags_follow_load_edit_and_unload() {
    let mut model = Model::default();
    let origin = [-16, 0, -16];
    assert!(model.terrain.apply_chunk(origin, &[AIR; 4096]));
    model.terrain.set([-1, 15, -1], DIRT);
    let check = |model: &Model, expected, faces| {
        let (SolidFaces { faces: solid, tags }, _, _) = terrain_surfaces(model, origin);
        assert_eq!(solid.len(), faces);
        assert_eq!(tags, vec![expected; faces]);
    };
    check(&model, DIRT, 6);
    // Each neighbour lives in a different section. Edits replace whole sections.
    for (section, index, id, expected, faces) in [
        ([0, 0, -16], 4080, WATER, DIRT | 32, 6),
        ([-16, 16, -16], 255, GRASS, DIRT | 96, 5),
        ([-16, 0, 0], 3855, MOSS_STONE, DIRT | 224, 4),
        ([0, 0, -16], 4080, ICE, DIRT | 192, 3),
        ([-16, 16, -16], 255, AIR, DIRT | 128, 4),
    ] {
        model.dirty_chunks.clear();
        let mut blocks = vec![AIR; 4096];
        blocks[index] = id;
        model.apply(ServerMessage::Chunk3d {
            origin: section,
            blocks,
        });
        assert!(model.dirty_chunks.contains(&origin));
        check(&model, expected, faces);
    }
    model.dirty_chunks.clear();
    model.apply(ServerMessage::UnloadColumn { column: [-1, 0] });
    assert!(model.dirty_chunks.contains(&origin));
    check(&model, DIRT, 5);
}

#[test]
fn tags_distinguish_shared_patterns_and_ignore_diagonals() {
    let mut model = Model::default();
    let origin = [0; 3];
    assert!(model.terrain.apply_chunk(origin, &[AIR; 4096]));
    model.terrain.set([2, 2, 2], GRASS);
    model.terrain.set([3, 2, 3], WATER);
    model.terrain.set([2, 3, 3], MOSS_STONE);
    let tags = terrain_surfaces(&model, origin).0.tags;
    assert_eq!(tags, [[GRASS; 6], [MOSS_STONE; 6]].concat());
    for id in [AIR, WATER, 31, 255] {
        assert_eq!(terrain_tag([AIR; 6], id), 255);
    }
}

#[test]
fn split_water_preserves_signed_faces_bed_and_chest_latch() {
    let mut model = Model::default();
    let origin = [-16, 0, -16];
    assert!(model.terrain.apply_chunk(origin, &[AIR; 4096]));
    model.terrain.set([-2, 4, -2], WATER);
    let (SolidFaces { faces: solid, tags }, water, _) = terrain_surfaces(&model, origin);
    assert!(tags.is_empty());
    assert!(solid.is_empty());
    assert_eq!(water.vertices.len(), 36);

    model.terrain.set([-2, 3, -2], STONE);
    model.terrain.set([-6, 4, -6], CHEST);
    model.terrain.set([-9, 4, -9], ICE);
    let (SolidFaces { faces: solid, tags }, water, _) = terrain_surfaces(&model, origin);
    assert_eq!(tags, [[STONE; 6], [ICE; 6], [CHEST; 6]].concat());
    assert_eq!(water.vertices.len(), 30);
    let mut expanded = Mesh::default();
    for face in solid {
        face.append_to(&mut expanded);
    }
    let solid = expanded;
    assert_eq!(solid.vertices.len(), 108);
    assert!(solid.vertices.iter().any(|v| v.pattern == 6));
    assert!(solid.vertices.iter().any(|v| v.pattern == 11));
    assert!(solid
        .vertices
        .iter()
        .any(|v| v.pattern == 2 && v.normal == [0., 1., 0.]));
}
