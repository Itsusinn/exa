mod vegetation;
use super::{vector, GameBridge};
use exa_client::{mesh::Mesh, presentation};
use godot::prelude::*;

#[godot_api(secondary)]
impl GameBridge {
    #[func]
    fn block_target(&self, yaw: f32, pitch: f32) -> VarDictionary {
        let m = &self.session.model;
        if !m.ready || self.session.demo {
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
        std::mem::take(&mut self.session.model.dirty_chunks)
            .into_iter()
            .map(|p| Vector3i::new(p[0], p[1], p[2]))
            .collect()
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
        let mesher = &self.session.distant_mesher;
        let tiles: Array<VarDictionary> = cache
            .tiles
            .iter()
            .map(|(c, d)| {
                vdict! { "key" => tile_key(*c), "stride" => i64::from(c.stride),
                "revision" => d.revision as i64, "mesh_revision" => d.mesh_revision as i64,
                "desired" => cache.desired.contains(c), "leaf" => cache.leaves.contains(c) }
            })
            .collect();
        let roots: Array<Vector3i> = cache.roots.iter().copied().map(tile_key).collect();
        let wanted: Array<Vector3i> = cache.desired.iter().copied().map(tile_key).collect();
        let leaves: Array<Vector3i> = cache.leaves.iter().copied().map(tile_key).collect();
        let split: Array<Vector3i> = cache
            .desired
            .difference(&cache.leaves)
            .copied()
            .map(tile_key)
            .collect();
        vdict! { "generation" => self.session.generation as i64, "epoch" => cache.epoch as i64,
        "center" => Vector2i::new(cache.center[0], cache.center[1]), "tiles" => &tiles,
        "roots" => &roots, "wanted" => &wanted, "leaves" => &leaves, "split" => &split,
        "wanted_count" => cache.desired.len() as i64, "cached_count" => cache.tiles.len() as i64,
        "pending" => cache.dirty.len() as i64, "in_flight" => i64::from(mesher.in_flight()),
        "ready" => i64::from(mesher.ready()), "raw_bytes" => cache.raw_bytes() as i64,
        "max_fine_vertices" => exa_client::distant::MAX_FINE_VERTICES as i64,
        "max_coarse_vertices" => exa_client::distant::MAX_COARSE_VERTICES as i64,
        "max_cached_tiles" => exa_protocol::MAX_CACHED_TILES as i64,
        "max_raw_bytes" => exa_protocol::MAX_DISTANT_CACHE_BYTES as i64,
        "discarded" => mesher.discarded as i64,
        "error" => mesher.error.as_deref().unwrap_or("") }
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
        let key = result.key;
        let vertices_count = result.mesh.vertices.len();
        let mesh_geometry = geometry(result.mesh);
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
        let (solid, water, anchors) = terrain_surfaces(&self.session.model, origin);
        let mut data = geometry(solid);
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

fn terrain_surfaces(
    model: &exa_client::session::Model,
    origin: [i32; 3],
) -> (Mesh, Mesh, vegetation::Anchors) {
    let mut anchors = vegetation::Anchors::default();
    let mut solid = presentation::terrain_chunk(model, origin);
    let mut water = Mesh::default();
    // Mesh::face writes opposite corners first. Move the face centre half a
    // cell inward to recover the owning voxel, including on negative axes.
    // Pattern 0 also encodes fallback terrain. Pattern 6 is a chest latch.
    let mut retained = 0;
    for start in (0..solid.vertices.len()).step_by(6) {
        let v = solid.vertices[start];
        // Skip non-candidates before looking up voxels (presentation::terrain_finish).
        let mut is_water = false;
        if matches!(v.pattern, 0 | 4 | 13)
            || (v.normal[1] == 1.0 && matches!(v.pattern, 2 | 3 | 7..=9))
        {
            let opposite = solid.vertices[start + 1];
            let cell = std::array::from_fn(|i| {
                ((v.position[i] + opposite.position[i] - v.normal[i]) * 0.5).floor() as i32
            });
            let block = model.terrain.get(cell);
            if v.pattern == 0 {
                is_water = block == exa_protocol::WATER;
            } else {
                anchors.consider(model, cell, v.normal.map(|n| n as i32), block);
            }
        }
        if is_water {
            water
                .vertices
                .extend_from_slice(&solid.vertices[start..start + 6]);
        } else {
            if start != retained {
                solid.vertices.copy_within(start..start + 6, retained);
            }
            retained += 6;
        }
    }
    solid.vertices.truncate(retained);
    (solid, water, anchors)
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

fn tile_key(key: exa_protocol::DistantTileKey) -> Vector3i {
    Vector3i::new(key.origin[0], i32::from(key.stride), key.origin[1])
}

pub(super) fn geometry(mesh: Mesh) -> VarDictionary {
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
        for (corner, i) in [0, 2, 1].into_iter().enumerate() {
            let v = tri[i];
            let index = triangle * 3 + corner;
            vertex_data[index] = vector(v.position);
            normal_data[index] = vector(v.normal);
            color_data[index] = Color::from_rgb(v.color[0], v.color[1], v.color[2]);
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
    use exa_protocol::{AIR, CHEST, ICE, STONE, WATER};

    #[test]
    fn split_water_preserves_signed_faces_bed_and_chest_latch() {
        let mut model = exa_client::session::Model::default();
        let origin = [-16, 0, -16];
        assert!(model.terrain.apply_chunk(origin, &[AIR; 4096]));
        model.terrain.set([-2, 4, -2], WATER);
        let (solid, water, _) = terrain_surfaces(&model, origin);
        assert!(solid.vertices.is_empty());
        assert_eq!(water.vertices.len(), 36);

        model.terrain.set([-2, 3, -2], STONE);
        model.terrain.set([-6, 4, -6], CHEST);
        model.terrain.set([-9, 4, -9], ICE);
        let (solid, water, _) = terrain_surfaces(&model, origin);
        assert_eq!(water.vertices.len(), 30);
        assert_eq!(solid.vertices.len(), 108);
        assert!(solid.vertices.iter().any(|v| v.pattern == 6));
        assert!(solid.vertices.iter().any(|v| v.pattern == 11));
        assert!(solid
            .vertices
            .iter()
            .any(|v| v.pattern == 2 && v.normal == [0., 1., 0.]));
    }
}
