pub(crate) mod near;
mod vegetation;
mod weather;
use super::{vector, GameBridge};
use exa_client::{mesh::Mesh, presentation};
use godot::prelude::*;

#[godot_api(secondary)]
impl GameBridge {
    /// Presentation only. Unknown or unmapped cells must never count as air.
    #[func]
    fn visual_cell(&self, cell: Vector3i) -> GString {
        let m = &self.session.model;
        let block = m.terrain.get([cell.x, cell.y, cell.z]);
        if block == exa_protocol::AIR {
            return "air".into();
        }
        m.item_registry
            .as_ref()
            .and_then(|r| r.block_item_id(block))
            .unwrap_or("")
            .into()
    }

    #[func]
    fn block_target(&self, yaw: f32, pitch: f32) -> VarDictionary {
        let m = &self.session.model;
        if !m.ready || self.session.demo() {
            return VarDictionary::new();
        }
        self.session
            .block_target(yaw, pitch)
            .map_or_else(VarDictionary::new, |p| {
                let item_id = m
                    .item_registry
                    .as_ref()
                    .and_then(|r| r.block_item_id(m.terrain.get(p)))
                    .unwrap_or("");
                vdict! { "position" => Vector3i::new(p[0],p[1],p[2]),
                "item_id" => item_id, "name" => m.item_label(item_id) }
            })
    }

    #[func]
    fn take_dirty_chunks(&mut self) -> Array<Vector3i> {
        self.near.reset(self.session.generation);
        self.near.invalidate(&self.session.model);
        std::mem::take(&mut self.session.model.dirty_chunks)
            .into_iter()
            .filter(|&p| self.near.dirty(&self.session.model, p))
            .map(|p| Vector3i::new(p[0], p[1], p[2]))
            .collect()
    }

    #[func]
    fn schedule_near(&mut self, feet: Vector3, refresh: VarArray) -> VarDictionary {
        self.near.schedule(
            &self.session.model,
            [feet.x, feet.y, feet.z],
            refresh
                .iter_shared()
                .filter_map(|v| v.try_to::<Vector3i>().ok())
                .map(|v| [v.x, v.y, v.z]),
        );
        let near = &self.near;
        vdict! {"outstanding"=>near.outstanding() as i64,"ready"=>near.ready() as i64,"pending"=>near.pending() as i64,
        "work_us"=>near.work_us() as i64,"submitted"=>near.submitted as i64,"discarded"=>near.discarded as i64,
        "air"=>near.air() as i64, "reused"=>near.reused as i64,
        "error"=>near.error().unwrap_or("")}
    }

    #[func]
    fn take_near_mesh(&mut self) -> VarDictionary {
        let Some(result) = self.near.take(&self.session.model, self.session.generation) else {
            return VarDictionary::new();
        };
        let [x, y, z] = result.origin;
        let wait = result.finished.elapsed().as_micros() as i64;
        let mut data = if result.solid.vertices.is_empty() && result.water.vertices.is_empty() {
            VarDictionary::new()
        } else {
            result.solid.upload()
        };
        if !result.water.vertices.is_empty() {
            data.set("water", &geometry(result.water));
        }
        result.anchors.attach(&mut data);
        vdict! {"origin"=>Vector3i::new(x,y,z),"data"=>&data,"anchors_only"=>result.anchors_only,
        "queue_us"=>result.queue_us,"work_us"=>result.work_us,"wait_us"=>wait}
    }

    #[func]
    fn has_chunk(&self, origin: Vector3i) -> bool {
        self.session
            .model
            .terrain
            .blocks
            .contains_key(&[origin.x, origin.y, origin.z])
    }

    /// Read-only render residency; these tiles are never gameplay/collision data.
    #[func]
    fn distant_state(&self) -> VarDictionary {
        let cache = &self.session.model.distant;
        let tiles: Array<VarDictionary> = cache
            .tiles
            .iter()
            .map(|(c, d)| {
                vdict! { "key" => tile_key(*c), "stride" => i64::from(c.stride),
                "revision" => d.revision as i64, "mesh_revision" => d.mesh_revision as i64,
                "desired" => cache.desired.contains(c), "leaf" => cache.leaves.contains(c) }
            })
            .collect();
        let mut state = self.distant_summary();
        self.add_distant_plan(&mut state);
        state.set("tiles", &tiles);
        state
    }

    /// Cheap probe while predicted motion is ahead of the authoritative view.
    #[func]
    fn distant_epoch(&self) -> i64 {
        self.session.model.distant.epoch as i64
    }

    #[func]
    fn distant_fallback_priority(&mut self, generation: i64, columns: Array<Vector3i>) {
        if generation == self.session.generation as i64 {
            self.session
                .distant_mesher
                .set_fallback_columns(columns.iter_shared().map(|key| [key.x, key.z]));
        }
    }

    /// Mesh revisions increase on every insert, including edits and re-entry
    /// after eviction. The caller verifies cached_count after merging rows and
    /// requests a full roster (since = -1) on any deletion.
    #[func]
    fn distant_poll(&self, generation: i64, epoch: i64, since: i64) -> VarDictionary {
        let cache = &self.session.model.distant;
        let mut state = self.distant_summary();
        let reset = generation != self.session.generation as i64;
        if reset || epoch != cache.epoch as i64 {
            self.add_distant_plan(&mut state);
        }
        let mut rows = Vec::new();
        for (key, data) in &cache.tiles {
            if reset || data.mesh_revision as i64 > since {
                rows.extend([
                    i64::from(key.origin[0]),
                    i64::from(key.stride),
                    i64::from(key.origin[1]),
                    data.revision as i64,
                    data.mesh_revision as i64,
                ]);
            }
        }
        state.set(
            "rows",
            &PackedInt64Array::from(rows.as_slice()).to_variant(),
        );
        state
    }

    /// Inspect the next result without consuming it, for a full GPU cache's
    /// replacement/eviction decision. The zero vector is not a valid tile key.
    #[func]
    fn distant_ready_key(&mut self) -> Vector3i {
        let session = &mut self.session;
        session
            .distant_mesher
            .peek_key(&mut session.model, session.generation)
            .map_or(Vector3i::ZERO, |key| tile_key(key.tile))
    }

    /// A full GPU cache can request a ready fine mesh to yield to a coarsening
    /// replacement. The yielded mesh remains dirty and is regenerated afterwards.
    #[func]
    fn prioritize_distant_mesh(&mut self, key: Vector3i) -> bool {
        let Ok(stride) = u8::try_from(key.y) else {
            return false;
        };
        let tile = exa_protocol::DistantTileKey {
            origin: [key.x, key.z],
            stride,
        };
        let session = &mut self.session;
        session
            .distant_mesher
            .prioritize(&mut session.model, session.generation, tile)
    }

    /// Returns at most one completed CPU mesh. Never waits for the worker.
    #[func]
    fn take_distant_mesh(&mut self) -> VarDictionary {
        let session = &mut self.session;
        let Some(result) = session
            .distant_mesher
            .take(&mut session.model, session.generation)
        else {
            return VarDictionary::new();
        };
        // The single ready slot is now free. Overlap the next CPU job with
        // conversion/upload instead of waiting for the following session tick.
        session
            .distant_mesher
            .pump(&mut session.model, session.generation);
        let key = result.key;
        let vertices_count = result.mesh.vertices.len();
        let mesh_geometry = distant_geometry(result.mesh);
        vdict! { "generation" => key.generation as i64, "epoch" => key.epoch as i64,
        "key" => tile_key(key.tile), "stride" => i64::from(key.tile.stride),
        "revision" => key.revision as i64, "mesh_revision" => key.mesh_revision as i64,
        "effective_stride" => i64::from(result.effective_stride),
            "degraded" => result.effective_stride > u16::from(key.tile.stride), "vertices_count" => vertices_count as i64,
            "geometry" => &mesh_geometry }
    }

    #[func]
    fn chunk_geometry(&self, origin: Vector3i) -> VarDictionary {
        let origin = [origin.x, origin.y, origin.z];
        if !exa_protocol::valid_voxel(origin)
            || origin.iter().any(|v| v.rem_euclid(16) != 0)
            || !self.session.model.terrain.blocks.contains_key(&origin)
        {
            return VarDictionary::new();
        }
        let (solid, water, anchors, tags) = terrain_surfaces(&self.session.model, origin);
        let mut data = Solid::new(&solid, &tags).upload();
        if !water.vertices.is_empty() {
            data.set("water", &geometry(water));
        }
        anchors.attach(&mut data);
        data
    }

    #[func]
    fn actor_geometry(&self, kind: i32) -> VarDictionary {
        let model = game_model_for_actor(kind);
        geometry(presentation::actors(&model))
    }

    #[func]
    fn item_geometry(&self) -> VarDictionary {
        let mut model = exa_client::session::Model::default();
        model.items.push(exa_protocol::GroundItem3d {
            instance: None,
            id: 1,
            position: [0.0; 3],
            item_id: String::new(),
        });
        geometry(presentation::actors(&model))
    }
}

// COLOR.a in voxel.gdshader. Reserve 255 for surfaces without near terrain data.
const BESIDE_WATER: u8 = 1 << 5;

fn terrain_tag(neighbors: [u8; 6], block: u8) -> u8 {
    use exa_protocol::{AIR, GRASS, MOSS_STONE, WATER};
    if matches!(block, AIR | WATER)
        || exa_protocol::block_parts(block).is_some()
        || !exa_protocol::valid_block(block)
    {
        return u8::MAX;
    }
    let mut tag = block;
    for i in [0, 1, 4, 5] {
        tag |= match neighbors[i] {
            WATER => BESIDE_WATER,
            MOSS_STONE => 1 << 7,
            _ => 0,
        };
    }
    if neighbors[3] == GRASS {
        tag |= 1 << 6;
    }
    tag
}

fn terrain_surfaces(
    model: &exa_client::session::Model,
    origin: [i32; 3],
) -> (
    Vec<presentation::TerrainFace>,
    Mesh,
    vegetation::Anchors,
    Vec<u8>,
) {
    let mut anchors = vegetation::Anchors::default();
    let mut water = Mesh::default();
    let mut tags = Vec::new();
    let mut solid = Vec::new();
    presentation::visit_terrain_faces(
        model,
        origin,
        |face| {
            if face.block == exa_protocol::WATER {
                face.append_to(&mut water);
            } else {
                solid.push(face);
            }
        },
        |cell, block, neighbors, mask| {
            let tag = terrain_tag(neighbors, block);
            tags.resize(tags.len() + mask.count_ones() as usize, tag);
            if tag != u8::MAX {
                anchors.consider_faces(
                    model,
                    cell,
                    block,
                    neighbors,
                    mask,
                    tag & BESIDE_WATER != 0,
                );
            }
        },
    );
    (solid, water, anchors, tags)
}

fn game_model_for_actor(kind: i32) -> exa_client::session::Model {
    let mut m = exa_client::session::Model::default();
    m.actors.push(exa_protocol::Actor3d {
        id: 1,
        kind: u8::from(kind != 0),
        position: [0.0; 3],
        yaw: 0.0,
        hp: 100,
        max_hp: 100,
    });
    m
}

impl GameBridge {
    fn add_distant_plan(&self, state: &mut VarDictionary) {
        let cache = &self.session.model.distant;
        let roots: Array<Vector3i> = cache.roots.iter().copied().map(tile_key).collect();
        let wanted: Array<Vector3i> = cache.desired.iter().copied().map(tile_key).collect();
        let leaves: Array<Vector3i> = cache.leaves.iter().copied().map(tile_key).collect();
        let split: Array<Vector3i> = cache
            .desired
            .difference(&cache.leaves)
            .copied()
            .map(tile_key)
            .collect();
        state.set("roots", &roots);
        state.set("wanted", &wanted);
        state.set("leaves", &leaves);
        state.set("split", &split);
    }

    fn distant_summary(&self) -> VarDictionary {
        let cache = &self.session.model.distant;
        let mesher = &self.session.distant_mesher;
        vdict! { "generation" => self.session.generation as i64, "epoch" => cache.epoch as i64,
        "center" => Vector2i::new(cache.center[0], cache.center[1]),
        "wanted_count" => cache.desired.len() as i64, "cached_count" => cache.tiles.len() as i64,
        "pending" => cache.dirty.len() as i64, "in_flight" => i64::from(mesher.in_flight()),
        "ready" => i64::from(mesher.ready()), "raw_bytes" => cache.raw_bytes() as i64,
        "max_fine_vertices" => exa_client::distant::MAX_FINE_VERTICES as i64,
        "max_coarse_vertices" => exa_client::distant::MAX_COARSE_VERTICES as i64,
        "max_cached_tiles" => exa_protocol::MAX_CACHED_TILES as i64,
        "max_raw_bytes" => exa_protocol::MAX_DISTANT_CACHE_BYTES as i64,
        "discarded" => mesher.discarded as i64,
        "error" => mesher.error().unwrap_or("") }
    }
}

fn tile_key(key: exa_protocol::DistantTileKey) -> Vector3i {
    Vector3i::new(key.origin[0], i32::from(key.stride), key.origin[1])
}

pub(super) fn geometry(mesh: Mesh) -> VarDictionary {
    mesh_geometry(mesh, &[])
}

fn triangle_alpha(tags: &[u8], triangle: usize) -> f32 {
    f32::from(tags.get(triangle / 2).copied().unwrap_or(u8::MAX)) / 255.0
}

// Vector and color values are plain Rust math data. Only upload() invokes
// the engine or allocates PackedArrays, exclusively on the calling main thread.
#[derive(Default)]
struct Solid {
    vertices: Vec<[Vector3; 6]>,
    normals: Vec<[Vector3; 6]>,
    colors: Vec<[Color; 6]>,
    uv: Vec<[Vector2; 6]>,
    patterns: Vec<[Vector2; 6]>,
}
impl Solid {
    fn new(faces: &[presentation::TerrainFace], tags: &[u8]) -> Self {
        let count = faces.len();
        let mut out = Self {
            vertices: vec![[Vector3::ZERO; 6]; count],
            normals: vec![[Vector3::ZERO; 6]; count],
            colors: vec![[Color::from_rgba(0., 0., 0., 0.); 6]; count],
            uv: vec![[Vector2::ZERO; 6]; count],
            patterns: vec![[Vector2::ZERO; 6]; count],
        };
        write_terrain(
            faces,
            tags,
            &mut out.vertices,
            &mut out.normals,
            &mut out.colors,
            &mut out.uv,
            &mut out.patterns,
        );
        out
    }

    fn upload(self) -> VarDictionary {
        vdict! {"vertices"=>&PackedVector3Array::from(self.vertices.as_flattened()),
        "normals"=>&PackedVector3Array::from(self.normals.as_flattened()),
        "colors"=>&PackedColorArray::from(self.colors.as_flattened()),
        "uv"=>&PackedVector2Array::from(self.uv.as_flattened()),
        "uv2"=>&PackedVector2Array::from(self.patterns.as_flattened())}
    }
}

fn write_terrain(
    faces: &[presentation::TerrainFace],
    tags: &[u8],
    vertices: &mut [[Vector3; 6]],
    normals: &mut [[Vector3; 6]],
    colors: &mut [[Color; 6]],
    uv: &mut [[Vector2; 6]],
    patterns: &mut [[Vector2; 6]],
) {
    debug_assert_eq!(faces.len(), tags.len());
    for (i, face) in faces.iter().enumerate() {
        let template = face.template();
        // Translate and scale unique corners before converting to Godot winding.
        let corner = |i: usize| vector(face.position(template[i].position));
        let (a, b, c, d) = (corner(0), corner(2), corner(1), corner(4));
        vertices[i] = [a, b, c, a, c, d];
        normals[i] = [vector(template[0].normal); 6];
        let ([r, g, b], pattern) = face.finish();
        colors[i] = [Color::from_rgba(r, g, b, f32::from(tags[i]) / 255.0); 6];
        let packed = f32::from(face.face_occlusion) + 256.0 * f32::from(face.bevel_mask);
        patterns[i] = [Vector2::new(pattern as f32, packed); 6];
        uv[i] = [
            Vector2::ZERO,
            Vector2::RIGHT,
            Vector2::ONE,
            Vector2::ZERO,
            Vector2::ONE,
            Vector2::DOWN,
        ];
    }
}

// Distant meshes contain only untagged Mesh::block_face quads. Keep the
// original expanded count for the transition budget and share corners only
// within a face, so normals, UV seams and material boundaries cannot change.
const DISTANT_CORNERS: [usize; 4] = [0, 2, 1, 4];

fn distant_indices(i: i32) -> [i32; 6] {
    let a = 4 * i;
    [a, a + 1, a + 2, a, a + 2, a + 3]
}

fn distant_geometry(mesh: Mesh) -> VarDictionary {
    let mut vertices = PackedVector3Array::new();
    let mut normals = PackedVector3Array::new();
    let mut colors = PackedColorArray::new();
    let mut uv = PackedVector2Array::new();
    let mut patterns = PackedVector2Array::new();
    let mut indices = PackedInt32Array::new();
    let (quads, remainder) = mesh.vertices.as_chunks::<6>();
    debug_assert!(remainder.is_empty());
    let len = quads.len() * 4;
    vertices.resize(len);
    normals.resize(len);
    colors.resize(len);
    uv.resize(len);
    patterns.resize(len);
    indices.resize(mesh.vertices.len());
    let positions = vertices.as_mut_slice().as_chunks_mut::<4>().0;
    let directions = normals.as_mut_slice().as_chunks_mut::<4>().0;
    let tints = colors.as_mut_slice().as_chunks_mut::<4>().0;
    let coords = uv.as_mut_slice().as_chunks_mut::<4>().0;
    let finishes = patterns.as_mut_slice().as_chunks_mut::<4>().0;
    let triangles = indices.as_mut_slice().as_chunks_mut::<6>().0;
    for (i, q) in quads.iter().enumerate() {
        positions[i] = DISTANT_CORNERS.map(|corner| vector(q[corner].position));
        directions[i] = [vector(q[0].normal); 4];
        let [r, g, b] = q[0].color;
        tints[i] = [Color::from_rgba(r, g, b, 1.); 4];
        coords[i] = [Vector2::ZERO, Vector2::RIGHT, Vector2::ONE, Vector2::DOWN];
        finishes[i] = [Vector2::new(q[0].pattern as f32, 0.); 4];
        triangles[i] = distant_indices(i as i32);
    }
    vdict! { "vertices"=>&vertices,"normals"=>&normals,"colors"=>&colors,"uv"=>&uv,"uv2"=>&patterns,"indices"=>&indices }
}

fn mesh_geometry(mesh: Mesh, tags: &[u8]) -> VarDictionary {
    debug_assert!(tags.is_empty() || tags.len() * 6 == mesh.vertices.len());
    let mut vertices = PackedVector3Array::new();
    let mut normals = PackedVector3Array::new();
    let mut colors = PackedColorArray::new();
    let mut uv = PackedVector2Array::new();
    let mut patterns = PackedVector2Array::new();
    let len = mesh.vertices.len();
    vertices.resize(len);
    normals.resize(len);
    colors.resize(len);
    uv.resize(len);
    patterns.resize(len);
    // One allocation and mutable-slice acquisition per attribute, not five
    // engine calls per vertex. All Godot storage remains on the main thread.
    let vertex_data = vertices.as_mut_slice();
    let normal_data = normals.as_mut_slice();
    let color_data = colors.as_mut_slice();
    let uv_data = uv.as_mut_slice();
    let pattern_data = patterns.as_mut_slice();
    // Convert the CPU mesh's counter-clockwise faces to Godot's clockwise winding.
    for (triangle, tri) in mesh.vertices.as_chunks::<3>().0.iter().enumerate() {
        let alpha = triangle_alpha(tags, triangle);
        for (corner, i) in [0, 2, 1].into_iter().enumerate() {
            let v = tri[i];
            let index = triangle * 3 + corner;
            vertex_data[index] = vector(v.position);
            normal_data[index] = vector(v.normal);
            color_data[index] = Color::from_rgba(v.color[0], v.color[1], v.color[2], alpha);
            uv_data[index] = Vector2::new(v.uv[0], v.uv[1]);
            pattern_data[index] = Vector2::new(
                v.pattern as f32,
                f32::from(v.face_occlusion) + 256.0 * f32::from(v.bevel_mask),
            );
        }
    }
    vdict! { "vertices" => &vertices, "normals" => &normals, "colors" => &colors, "uv" => &uv, "uv2" => &patterns }
}

#[cfg(test)]
mod tests {
    use super::*;
    use exa_protocol::{ServerMessage, AIR, CHEST, DIRT, GRASS, ICE, MOSS_STONE, STONE, WATER};

    #[test]
    fn indexed_distant_faces_preserve_winding_uv_and_flat_attributes() {
        let mut mesh = Mesh::default();
        mesh.cuboid([-16., 4., -512.], [4., 7., 16.], [0.2, 0.3, 0.5], 8);
        for (i, q) in mesh.vertices.as_chunks::<6>().0.iter().enumerate() {
            let corners = DISTANT_CORNERS.map(|corner| q[corner]);
            assert_eq!(
                corners.map(|v| v.uv),
                [[0., 0.], [1., 0.], [1., 1.], [0., 1.]]
            );
            for (index, original) in distant_indices(i as i32)
                .into_iter()
                .zip([0, 2, 1, 3, 5, 4])
            {
                let v = corners[index as usize - 4 * i];
                assert_eq!(v.position, q[original].position);
                assert_eq!(v.uv, q[original].uv);
                assert_eq!(q[0].normal, q[original].normal);
                assert_eq!(q[0].color, q[original].color);
                assert_eq!(q[0].pattern, q[original].pattern);
                assert_eq!((q[original].face_occlusion, q[original].bevel_mask), (0, 0));
            }
        }
    }

    #[test]
    fn both_triangles_share_a_byte_and_untagged_geometry_stays_opaque() {
        let tags = [DIRT | 224, GRASS, ICE];
        for triangle in 0..6 {
            assert_eq!(triangle_alpha(&[], triangle), 1.0);
            let decoded = (triangle_alpha(&tags, triangle) * 255.0).round() as u8;
            assert_eq!(decoded, tags[triangle / 2]);
        }
    }

    #[test]
    fn signed_section_tags_follow_load_edit_and_unload() {
        let mut model = exa_client::session::Model::default();
        let origin = [-16, 0, -16];
        assert!(model.terrain.apply_chunk(origin, &[AIR; 4096]));
        model.terrain.set([-1, 15, -1], DIRT);
        let check = |model: &exa_client::session::Model, expected, faces| {
            let (solid, _, _, tags) = terrain_surfaces(model, origin);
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
        let mut model = exa_client::session::Model::default();
        let origin = [0; 3];
        assert!(model.terrain.apply_chunk(origin, &[AIR; 4096]));
        model.terrain.set([2, 2, 2], GRASS);
        model.terrain.set([3, 2, 3], WATER);
        model.terrain.set([2, 3, 3], MOSS_STONE);
        let (_, _, _, tags) = terrain_surfaces(&model, origin);
        assert_eq!(tags, [[GRASS; 6], [MOSS_STONE; 6]].concat());
        for id in [AIR, WATER, 31, 255] {
            assert_eq!(terrain_tag([AIR; 6], id), 255);
        }
    }

    #[test]
    fn compact_faces_match_expanded_upload_attributes() {
        let mut model = exa_client::session::Model::default();
        let origin = [-16, 0, -16];
        assert!(model.terrain.apply_chunk(origin, &[AIR; 4096]));
        for (cell, block) in [
            ([-1, 15, -1], CHEST),
            ([-2, 15, -1], WATER),
            ([-1, 14, -1], GRASS),
            ([-2, 14, -1], DIRT),
            ([-2, 14, -2], MOSS_STONE),
            ([-8, 0, -8], ICE),
            (
                [-7, 1, -8],
                exa_protocol::FurnitureKind::MedicalCabinet
                    .block(exa_protocol::FurnitureFacing::NegX),
            ),
        ] {
            model.terrain.set(cell, block);
        }
        let (faces, water, _, tags) = terrain_surfaces(&model, origin);
        let mut old_water = Mesh::default();
        let mut old_tags = Vec::new();
        let old = presentation::terrain_sections(
            &model,
            origin,
            Some(&mut old_water),
            |_, block, neighbors, mask| {
                let tag = terrain_tag(neighbors, block);
                old_tags.resize(old_tags.len() + mask.count_ones() as usize, tag);
            },
        );
        assert_eq!(tags, old_tags);
        assert_eq!(water.vertices.len(), old_water.vertices.len());
        for (a, b) in water.vertices.iter().zip(&old_water.vertices) {
            assert_eq!(a.position, b.position);
            assert_eq!(a.normal, b.normal);
            assert_eq!(a.color, b.color);
            assert_eq!(a.uv, b.uv);
            assert_eq!(a.pattern, b.pattern);
            assert_eq!(a.occlusion, b.occlusion);
            assert_eq!(a.face_occlusion, b.face_occlusion);
            assert_eq!(a.bevel_mask, b.bevel_mask);
        }
        assert_eq!(faces.len() * 6, old.vertices.len());
        let mut vertices = vec![[Vector3::ZERO; 6]; faces.len()];
        let mut normals = vertices.clone();
        let mut colors = vec![[Color::from_rgba(0., 0., 0., 0.); 6]; faces.len()];
        let mut uv = vec![[Vector2::ZERO; 6]; faces.len()];
        let mut patterns = uv.clone();
        write_terrain(
            &faces,
            &tags,
            &mut vertices,
            &mut normals,
            &mut colors,
            &mut uv,
            &mut patterns,
        );
        let (triangles, remainder) = old.vertices.as_chunks::<3>();
        assert!(remainder.is_empty());
        for (triangle, tri) in triangles.iter().enumerate() {
            let i = triangle / 2;
            for (corner, source) in [0, 2, 1].into_iter().enumerate() {
                let k = triangle % 2 * 3 + corner;
                let v = tri[source];
                let [r, g, b] = v.color;
                let alpha = triangle_alpha(&old_tags, triangle);
                assert_eq!(vertices[i][k], vector(v.position));
                assert_eq!(normals[i][k], vector(v.normal));
                assert_eq!(colors[i][k], Color::from_rgba(r, g, b, alpha));
                assert_eq!(uv[i][k], Vector2::new(v.uv[0], v.uv[1]));
                let packed = f32::from(v.face_occlusion) + 256.0 * f32::from(v.bevel_mask);
                assert_eq!(patterns[i][k], Vector2::new(v.pattern as f32, packed));
            }
        }
    }

    #[test]
    fn split_water_preserves_signed_faces_bed_and_chest_latch() {
        let mut model = exa_client::session::Model::default();
        let origin = [-16, 0, -16];
        assert!(model.terrain.apply_chunk(origin, &[AIR; 4096]));
        model.terrain.set([-2, 4, -2], WATER);
        let (solid, water, _, tags) = terrain_surfaces(&model, origin);
        assert!(tags.is_empty());
        assert!(solid.is_empty());
        assert_eq!(water.vertices.len(), 36);

        model.terrain.set([-2, 3, -2], STONE);
        model.terrain.set([-6, 4, -6], CHEST);
        model.terrain.set([-9, 4, -9], ICE);
        let (solid, water, _, tags) = terrain_surfaces(&model, origin);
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
}
