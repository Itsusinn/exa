use crate::mesh::{Mesh, Vertex};
pub use exa_client_core::frontier::preview::Target as FrontierTarget;
use exa_client_core::voxel::Client3d;
pub use exa_process::process::{pump_hydraulic_power_w, PUMP_PRESSURE_PA};
use exa_protocol::*;
pub use exa_simulation::equipment::ports as equipment_ports;
pub use exa_simulation::equipment::{
    collision_boxes as equipment_collision_boxes, tank_nozzle_length_m, WorldHit,
};
pub use exa_simulation::equipment::{process_capacity_m3, tank_capacity_m3};
pub use exa_simulation::{overlaps_block, targeting::frontier::Obstacles as InteractionObstacles};

/// A player can obscure a caption without exposing their identity or health.
#[derive(Clone, Copy, Debug, PartialEq)]
pub enum ActorHint {
    Obscured,
    Zombie { hp: i32, max_hp: i32, distance: f32 },
}

pub fn actor_in_front(
    model: &Client3d,
    aim: &exa_simulation::targeting::frontier::Aim,
) -> Option<ActorHint> {
    let (actor, distance) = model
        .actors
        .iter()
        .filter(|a| a.hp > 0 && !(a.kind == 0 && a.id == model.player_id))
        .filter_map(|a| aim.actor_distance(a.position).map(|d| (a, d)))
        // The player ID space wins equal distances, independent of snapshot order.
        .min_by(|(a, da), (b, db)| da.total_cmp(db).then(a.id.cmp(&b.id)))?;
    Some(
        if actor.kind == 1 && actor.id >= 1 << 31 && actor.hp <= actor.max_hp {
            ActorHint::Zombie {
                hp: actor.hp,
                max_hp: actor.max_hp,
                distance,
            }
        } else {
            ActorHint::Obscured
        },
    )
}

/// A clear ray can still miss a vehicle corner or a resident's reserved standing cell.
pub fn frontier_occupies(model: &Client3d, cell: [i32; 3], block: u8) -> bool {
    use exa_simulation::{equipment::CollisionBox, targeting::resident::actor_bounds};
    let Some(scene) = model.online().and_then(|o| o.scene()) else {
        return false;
    };
    let obstacles = scene.obstacles();
    if obstacles.residents.iter().any(|&feet| {
        let bounds = actor_bounds(feet);
        cell[1].abs_diff(feet[1].floor() as i32) <= 1
            && [0, 2].into_iter().all(|i| {
                (bounds.min[i].floor() as i32..=bounds.max[i].floor() as i32).contains(&cell[i])
            })
    }) {
        return true;
    }
    obstacles.vehicles.boxes().iter().any(|vehicle| {
        if let Some(parts) = block_parts(block) {
            parts.iter().any(|part| {
                let (min, max) = part.bounds_at(cell);
                vehicle.overlaps(&CollisionBox { min, max })
            })
        } else {
            vehicle.overlaps(&CollisionBox {
                min: cell.map(|n| n as f32),
                max: cell.map(|n| (n + 1) as f32),
            })
        }
    })
}

/// Local captions are keyed by stable IDs. Keep server names for receipt matching
/// and server definitions for quantities, effects, durability and measurements.
pub fn item_name<'a>(model: &'a Client3d, id: &'a str) -> &'a str {
    item_name_from_registry(model.item_registry.as_ref(), id)
}

pub fn item_name_from_registry<'a>(registry: Option<&'a ItemRegistry>, id: &'a str) -> &'a str {
    match id {
        FIELD_SUPPLIES => "野外补给",
        "exa:supplies" => "补给品",
        _ => exa_catalog::registry()
            .ok()
            .and_then(|r| r.get(id))
            .map_or_else(
                || registry.map_or(id, |r| r.display_name(id)),
                |d| d.name.as_str(),
            ),
    }
}

/// Only known IDs have a localized category. Use the current login's kind for them.
pub fn item_category(definition: &ItemDefinition) -> Option<&ItemKind> {
    exa_catalog::registry().ok()?.get(&definition.id)?;
    Some(&definition.kind)
}

/// Borrow equipment and section membership without exposing the rest of the session.
#[derive(Clone, Copy)]
pub struct EquipmentView<'a>(&'a exa_simulation::grid::Grid);

impl<'a> EquipmentView<'a> {
    pub fn new(model: &'a Client3d) -> Self {
        Self(&model.terrain)
    }

    pub fn rows(self) -> &'a std::collections::BTreeMap<u64, Equipment> {
        &self.0.equipment
    }

    pub fn at_cell(self, cell: [i32; 3]) -> impl Iterator<Item = &'a Equipment> {
        self.0.equipment.at_cell(cell)
    }

    pub fn has_section(self, origin: [i32; 3]) -> bool {
        self.0.blocks.contains_key(&origin)
    }
}

pub mod near;
pub mod weather;
pub mod wiring;

/// Identity of a *committed* all-air section. A halo edit cannot expose a
/// face in air. Replacement, including unload/reload at the same coordinates,
/// must still pass through the normal upload and coverage handoff.
pub struct AirSection(std::sync::Weak<exa_simulation::grid::Section>);

impl AirSection {
    pub fn from_snapshot(model: &Client3d, origin: [i32; 3]) -> Option<Self> {
        let section = model.terrain.blocks.get(&origin)?;
        let mut bytes = Vec::with_capacity(4096);
        section.append_to(&mut bytes);
        (bytes == [AIR; 4096]).then(|| Self(std::sync::Arc::downgrade(section)))
    }

    pub fn unchanged(&self, model: &Client3d, origin: [i32; 3]) -> bool {
        model
            .terrain
            .blocks
            .get(&origin)
            .is_some_and(|section| std::sync::Arc::as_ptr(section) == self.0.as_ptr())
    }
}

/// Immutable 3x3x3 neighborhood used by culling, AO and canopy queries.
/// Keep fine previews independent of collision data and copy only devices
/// whose footprint intersects the nine columns.
pub fn terrain_snapshot(model: &Client3d, [x, y, z]: [i32; 3]) -> Box<Client3d> {
    let mut snapshot = Box::<Client3d>::default();
    let mut columns = Vec::with_capacity(9);
    for dx in [-16, 0, 16] {
        for dz in [-16, 0, 16] {
            let key = DistantTileKey {
                origin: [x + dx, z + dz],
                stride: 1,
            };
            columns.push(key.origin.map(|c| c.div_euclid(16)));
            if model.distant.desired.contains(&key) {
                if let Some(tile) = model.distant.tiles.get(&key) {
                    snapshot.distant.desired.insert(key);
                    snapshot.distant.tiles.insert(key, tile.clone());
                }
            }
            for dy in [-16, 0, 16] {
                let p = [x + dx, y + dy, z + dz];
                if let Some(section) = model.terrain.blocks.get(&p) {
                    snapshot.terrain.blocks.insert(p, section.clone());
                }
            }
        }
    }
    if !model.terrain.equipment.is_empty() {
        for device in model.terrain.equipment.in_columns(columns) {
            snapshot.terrain.equipment.insert(device.id, device.clone());
        }
    }
    snapshot
}

pub fn tank_capacity_for_size(size: TankSize) -> f64 {
    tank_capacity_m3(&Equipment {
        id: 1,
        revision: 0,
        kind: EquipmentKind::Tank,
        origin: [0; 3],
        axis: 0,
        tank_size: Some(size),
        column_design: None,
        pipe_ends: None,
        contents: vec![],
        internal_energy_j: 0.0,
        enabled: false,
        unit_enabled: false,
        utility: None,
        opening: 1.0,
        pump_reversed: false,
        thermal: None,
        reading: None,
    })
}

pub fn terrain_chunk(model: &Client3d, origin: [i32; 3]) -> Mesh {
    terrain_sections(model, origin, None, |_, _, _, _| {})
}

// Halo indices run X, Z, Y. Fine distant solids affect AO and bevels only.
// Neither sentinel is a block ID. Both must expose faces like unknown space.
const FAR_SOLID: u8 = 254;
const STEPS: [i32; 6] = [-1, 1, -324, 324, -18, 18];
// Outward offsets for bottom/right in Mesh::block_face UV order.
const UV_STEPS: [[i32; 2]; 6] = [
    [-324, -18],
    [-324, 18],
    [-1, 18],
    [-1, -18],
    [-324, 1],
    [-324, -1],
];

fn occupied(block: u8) -> bool {
    !matches!(block, AIR | WATER | 255) && block_parts(block).is_none()
}

// Reuse the exact vertex order and UVs from Mesh, including duplicated corners.
// Unit terrain faces need only translation, never per-vertex scaling.
static UNIT_FACES: std::sync::LazyLock<[[Vertex; 6]; 6]> = std::sync::LazyLock::new(|| {
    let mut mesh = Mesh::default();
    std::array::from_fn(|face| {
        mesh.vertices.clear();
        mesh.block_face([0.; 3], [1.; 3], face, [0.; 3], 0);
        std::array::from_fn(|i| mesh.vertices[i])
    })
});

/// Optionally split water as faces are emitted. Report each visible solid
/// voxel (or furniture part) once, with authoritative neighbors and face bits in NORMALS order.
pub fn terrain_sections(
    model: &Client3d,
    origin: [i32; 3],
    mut water: Option<&mut Mesh>,
    visible: impl FnMut([i32; 3], u8, [u8; 6], u8),
) -> Mesh {
    let mut solid = Mesh::default();
    visit_terrain_faces(
        model,
        origin,
        |face| {
            let mesh = if face.block == WATER {
                water.as_deref_mut().unwrap_or(&mut solid)
            } else {
                &mut solid
            };
            face.append_to(mesh);
        },
        visible,
    );
    solid
}

/// A unit face before expansion into the host's vertex layout and winding.
#[derive(Clone, Copy)]
pub struct TerrainFace {
    pub cell: [i32; 3],
    pub block: u8,
    side: u8,
    part: Option<&'static FurnitureBox>,
    pub face_occlusion: u8,
    pub bevel_mask: u8,
}

impl TerrainFace {
    pub fn template(&self) -> &'static [Vertex; 6] {
        &UNIT_FACES[self.side as usize]
    }

    pub fn finish(&self) -> ([f32; 3], u32) {
        self.part.map_or_else(
            || terrain_finish(self.block, self.side as usize),
            |part| furniture_finish(part.material),
        )
    }

    pub fn position(&self, unit: [f32; 3]) -> [f32; 3] {
        std::array::from_fn(|i| {
            let local = self.part.map_or(unit[i], |part| {
                if unit[i] == 0.0 {
                    part.min[i]
                } else {
                    part.max[i]
                }
            });
            self.cell[i] as f32 + local
        })
    }

    pub fn append_to(&self, mesh: &mut Mesh) {
        let (color, pattern) = self.finish();
        for (mut vertex, k) in self.template().iter().copied().zip([0, 2, 1, 0, 3, 2]) {
            vertex.position = self.position(vertex.position);
            vertex.color = color;
            vertex.pattern = pattern;
            vertex.occlusion = 1.0 - f32::from((self.face_occlusion >> (2 * k)) & 3) * 0.18;
            vertex.face_occlusion = self.face_occlusion;
            vertex.bevel_mask = self.bevel_mask;
            mesh.vertices.push(vertex);
        }
    }
}

// A sealed section needs no AO halo. Only the six touching planes matter:
// at y=0 the missing lower plane never exposes a face.
fn sealed(model: &Client3d, [x, y, z]: [i32; 3]) -> bool {
    for (pos, offset, row, col) in [
        ([x - 16, y, z], 15, 256, 16),
        ([x + 16, y, z], 0, 256, 16),
        ([x, y - 16, z], 3840, 16, 1),
        ([x, y + 16, z], 0, 16, 1),
        ([x, y, z - 16], 240, 256, 1),
        ([x, y, z + 16], 0, 256, 1),
    ] {
        if pos[1] < 0 {
            continue;
        }
        let Some(section) = model.terrain.blocks.get(&pos) else {
            return false;
        };
        for r in 0..16 {
            for c in 0..16 {
                if !occupied(section[offset + r * row + c * col]) {
                    return false;
                }
            }
        }
    }
    true
}

pub fn visit_terrain_faces(
    model: &Client3d,
    origin: [i32; 3],
    mut emit: impl FnMut(TerrainFace),
    mut visible: impl FnMut([i32; 3], u8, [u8; 6], u8),
) {
    let Some(center) = model.terrain.blocks.get(&origin) else {
        return;
    };
    let mut bytes = Vec::with_capacity(4096);
    center.append_to(&mut bytes);
    if bytes.iter().all(|&b| b == AIR) {
        return;
    }
    let opaque = bytes.iter().copied().all(occupied);
    if opaque && sealed(model, origin) {
        return;
    }
    let mut halo = [255; 18 * 18 * 18];
    // Copy contiguous center rows and just the touching slice of each neighbor.
    // Resolve each optional fine tile once instead of querying it per cell.
    let spans = [(-16, 0usize..1, 15usize), (0, 1..17, 0), (16, 17..18, 0)];
    for (dy, ys, sy) in spans.clone() {
        let y = origin[1] + dy;
        if !(0..WORLD_HEIGHT).contains(&y) {
            continue;
        }
        for (dz, zs, sz) in spans.clone() {
            for (dx, xs, sx) in spans.clone() {
                let pos = [origin[0] + dx, y, origin[2] + dz];
                let near = model.terrain.blocks.get(&pos);
                let key = DistantTileKey {
                    origin: [pos[0], pos[2]],
                    stride: 1,
                };
                let far = if near.is_none() && model.distant.desired.contains(&key) {
                    model.distant.tiles.get(&key)
                } else {
                    None
                };
                if near.is_none() && far.is_none() {
                    continue;
                }
                for (iy, hy) in ys.clone().enumerate() {
                    for (iz, hz) in zs.clone().enumerate() {
                        let dst = xs.start + 18 * (hz + 18 * hy);
                        let src = sx + 16 * (sz + iz + 16 * (sy + iy));
                        if pos == origin {
                            halo[dst..dst + 16].copy_from_slice(&bytes[src..src + 16]);
                        } else if let Some(section) = near {
                            for i in 0..xs.len() {
                                halo[dst + i] = section[src + i];
                            }
                        } else if let Some(tile) = far {
                            for i in 0..xs.len() {
                                if occupied(tile.blocks[256 * y as usize + src + i]) {
                                    halo[dst + i] = FAR_SOLID;
                                }
                            }
                        }
                    }
                }
            }
        }
    }
    // Even a uniformly solid section can expose a boundary against missing,
    // water or empty neighbors. Only its strict interior is unconditionally hidden.
    for ly in 0..16 {
        for lz in 0..16 {
            let row = 1 + 18 * (lz + 1 + 18 * (ly + 1));
            let boundary_only = opaque && ly != 0 && ly != 15 && lz != 0 && lz != 15;
            for lx in (0..16).step_by(if boundary_only { 15 } else { 1 }) {
                let i = row + lx;
                let block = halo[i];
                if matches!(block, AIR | 255) {
                    continue;
                }
                let neighbors = [
                    halo[i - 1],
                    halo[i + 1],
                    halo[i - 324],
                    halo[i + 324],
                    halo[i - 18],
                    halo[i + 18],
                ];
                let cell = [
                    origin[0] + lx as i32,
                    origin[1] + ly as i32,
                    origin[2] + lz as i32,
                ];
                let exposed = |b| {
                    b == AIR
                        || b >= FAR_SOLID
                        || (b == WATER && block != WATER)
                        || block_parts(b).is_some()
                };
                if let Some(parts) = block_parts(block) {
                    for part in parts {
                        let mut mask = 0;
                        for (side, neighbor) in neighbors.into_iter().enumerate() {
                            let on_boundary = if side % 2 == 0 {
                                part.min[side / 2] == 0.0
                            } else {
                                part.max[side / 2] == 1.0
                            };
                            if on_boundary && !exposed(neighbor) {
                                continue;
                            }
                            mask |= 1 << side;
                            emit(TerrainFace {
                                cell,
                                block,
                                side: side as u8,
                                part: Some(part),
                                face_occlusion: 0,
                                bevel_mask: 0,
                            });
                        }
                        visible(cell, block, neighbors, mask);
                    }
                    continue;
                }
                if !exposed(neighbors[0])
                    && !exposed(neighbors[1])
                    && !exposed(neighbors[2])
                    && !exposed(neighbors[3])
                    && !exposed(neighbors[4])
                    && !exposed(neighbors[5])
                {
                    continue;
                }
                let mut mask = 0;
                for (face, neighbor) in neighbors.into_iter().enumerate() {
                    if !exposed(neighbor) || (cell[1] == 0 && face == 2) {
                        continue;
                    }
                    mask |= 1 << face;
                    let [bottom, right] = UV_STEPS[face];
                    let edges = [bottom, right, -bottom, -right];
                    let base = i as i32 + STEPS[face];
                    let mut packed = 0;
                    let mut bevel = 0;
                    for k in 0..4 {
                        let a = edges[k];
                        let b = edges[(k + 3) % 4];
                        let count = corner_count(
                            occupied(halo[(base + a) as usize]),
                            occupied(halo[(base + b) as usize]),
                            occupied(halo[(base + a + b) as usize]),
                        );
                        packed |= count << (2 * k);
                        if block != WATER && !occupied(halo[(i as i32 + a) as usize]) {
                            bevel |= 1 << k;
                        }
                    }
                    emit(TerrainFace {
                        cell,
                        block,
                        side: face as u8,
                        part: None,
                        face_occlusion: packed,
                        bevel_mask: bevel,
                    });
                }
                if block != WATER && mask != 0 {
                    visible(
                        cell,
                        block,
                        neighbors.map(|b| if b == FAR_SOLID { 255 } else { b }),
                        mask,
                    );
                }
            }
        }
    }
}

fn furniture_finish(material: FurnitureMaterial) -> ([f32; 3], u32) {
    use FurnitureMaterial::*;
    match material {
        Wood => ([0.65, 0.48, 0.31], 1),
        Bedding => ([0.19, 0.43, 0.52], 0),
        Pillow => ([0.96, 0.91, 0.78], 0),
        Steel => ([0.36, 0.43, 0.48], 0),
        Enamel => ([0.85, 0.94, 0.91], 0),
        MedicalMark => ([0.03, 0.50, 0.38], 0),
        Gravel => terrain_finish(GRAVEL, 3),
        PaintedMetal => ([0.80, 0.27, 0.10], 0),
    }
}

pub(crate) fn terrain_finish(block: u8, face: usize) -> ([f32; 3], u32) {
    match block {
        GRASS if face == 3 => ([0.46, 0.62, 0.32], 3),
        GRASS | DIRT => ([0.48, 0.36, 0.24], 3),
        STONE => ([0.56, 0.58, 0.53], 2),
        WOOD => ([0.43, 0.32, 0.21], 1),
        LEAVES => ([0.33, 0.51, 0.27], 4),
        WATER => ([0.29, 0.49, 0.58], 0),
        PLANK => ([0.65, 0.51, 0.33], 1),
        CHEST => ([0.62, 0.39, 0.18], if face == 5 { 6 } else { 5 }),
        SAND => ([0.78, 0.70, 0.49], 7),
        SANDSTONE => ([0.69, 0.56, 0.36], 8),
        GRAVEL | ROAD_STEP..=ROAD_LANDING => ([0.48, 0.48, 0.44], 9),
        CLAY => ([0.47, 0.43, 0.36], 7),
        SNOW => ([0.90, 0.94, 0.96], 10),
        ICE => ([0.53, 0.75, 0.84], 11),
        MOSS_STONE => ([0.36, 0.45, 0.28], 8),
        BASALT => ([0.24, 0.26, 0.28], 8),
        BIRCH_WOOD => ([0.82, 0.81, 0.70], 12),
        BIRCH_LEAVES => ([0.52, 0.63, 0.28], 13),
        PINE_WOOD => ([0.34, 0.24, 0.17], 12),
        PINE_LEAVES => ([0.19, 0.34, 0.26], 13),
        COAL_ORE => ([0.17, 0.18, 0.19], 14),
        IRON_ORE => ([0.65, 0.43, 0.30], 14),
        COPPER_ORE => ([0.41, 0.64, 0.48], 14),
        _ => furniture(block).map_or(([0.5, 0.5, 0.5], 0), |(kind, facing)| {
            furniture_finish(kind.boxes(facing)[0].material)
        }),
    }
}

fn corner_count(a: bool, b: bool, diagonal: bool) -> u8 {
    if a && b {
        3
    } else {
        u8::from(a) + u8::from(b) + u8::from(diagonal)
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::mesh::NORMALS;
    use exa_simulation::grid::Grid;

    #[test]
    fn furniture_and_step_mesh_matches_parts_and_keeps_the_wall_behind_gaps() {
        let mut model = Client3d::default();
        let origin = [-16, 0, 0];
        assert!(model.terrain.apply_chunk(origin, &[AIR; 4096]));
        let cell = [-1, 2, 4];
        for block in 24..=ROAD_LANDING {
            model.terrain.set(cell, block);
            let mesh = terrain_sections(&model, origin, None, |_, _, _, _| {});
            let parts = block_parts(block).unwrap();
            assert_eq!(mesh.vertices.len(), 36 * parts.len());
            for (vertices, part) in mesh.vertices.as_chunks::<36>().0.iter().zip(parts) {
                let (lo, hi) = part.bounds_at(cell);
                for axis in 0..3 {
                    assert!(vertices.iter().any(|v| v.position[axis] == lo[axis]));
                    assert!(vertices.iter().any(|v| v.position[axis] == hi[axis]));
                    assert!(vertices
                        .iter()
                        .all(|v| [lo[axis], hi[axis]].contains(&v.position[axis])));
                }
                assert!(vertices
                    .iter()
                    .all(|v| (v.color, v.pattern) == furniture_finish(part.material)));
            }
        }
        model
            .terrain
            .set(cell, FurnitureKind::Shelf.block(FurnitureFacing::PosZ));
        model.terrain.set([-1, 2, 3], STONE);
        let mut mask = 0;
        terrain_sections(&model, origin, None, |_, block, _, faces| {
            if block == STONE {
                mask = faces
            }
        });
        assert_eq!(mask, 63);
    }

    #[test]
    fn cached_neighbors_match_grid_queries_across_signed_edges_water_and_unloads() {
        let mut m = Client3d::default();
        for x in [-16, 0, 16] {
            for z in [-16, 0, 16] {
                for y in [0, 16] {
                    let blocks: Vec<_> = (0..4096).map(|i| ((i * 17 + i / 19) % 9) as u8).collect();
                    assert!(m.terrain.apply_chunk([x, y, z], &blocks));
                }
            }
        }
        for unloaded in [false, true] {
            if unloaded {
                m.terrain.unload_column([-1, 0]);
            }
            for origin in [[0, 0, 0], [-16, 16, -16], [16, 0, 16], [0, 16, 0]] {
                let mesh = terrain_chunk(&m, origin);
                let mut reference = Mesh::default();
                for y in origin[1]..origin[1] + 16 {
                    for z in origin[2]..origin[2] + 16 {
                        for x in origin[0]..origin[0] + 16 {
                            let block = m.terrain.get([x, y, z]);
                            if block == AIR || block == 255 {
                                continue;
                            }
                            for (face, normal) in NORMALS.iter().enumerate() {
                                let neighbor = m.terrain.get([
                                    x + normal[0] as i32,
                                    y + normal[1] as i32,
                                    z + normal[2] as i32,
                                ]);
                                if (neighbor != AIR
                                    && !(neighbor == WATER && block != WATER)
                                    && neighbor != 255)
                                    || (y == 0 && face == 2)
                                {
                                    continue;
                                }
                                let (color, pattern) = terrain_finish(block, face);
                                reference.block_face(
                                    [x as f32, y as f32, z as f32],
                                    [1.0; 3],
                                    face,
                                    color,
                                    pattern,
                                );
                            }
                        }
                    }
                }
                let topology = |mesh: Mesh| {
                    mesh.vertices
                        .into_iter()
                        .map(|v| (v.position, v.normal, v.uv, v.pattern, v.color))
                        .collect::<Vec<_>>()
                };
                assert_eq!(
                    topology(mesh),
                    topology(reference),
                    "origin={origin:?}, unloaded={unloaded}"
                );
            }
        }
        assert!(terrain_chunk(&m, [-16, 0, 0]).vertices.is_empty());
    }

    #[test]
    fn sealed_checks_each_touching_plane_at_signed_coordinates() {
        let mut m = Client3d::default();
        let origin = [-16, 16, -16];
        assert!(m.terrain.apply_chunk(origin, &[STONE; 4096]));
        let adjacent = [
            ([-32, 16, -16], [-17, 21, -6]),
            ([0, 16, -16], [0, 21, -6]),
            ([-16, 0, -16], [-11, 15, -6]),
            ([-16, 32, -16], [-11, 32, -6]),
            ([-16, 16, -32], [-11, 26, -17]),
            ([-16, 16, 0], [-11, 26, 0]),
        ];
        for (section, _) in adjacent {
            assert!(m.terrain.apply_chunk(section, &[DIRT; 4096]));
        }
        assert!(sealed(&m, origin));
        for (section, cell) in adjacent {
            for block in [AIR, WATER] {
                m.terrain.set(cell, block);
                assert!(!sealed(&m, origin));
                assert_eq!(terrain_chunk(&m, origin).vertices.len(), 6);
            }
            m.terrain.blocks.remove(&section);
            assert!(!sealed(&m, origin));
            assert_eq!(terrain_chunk(&m, origin).vertices.len(), 256 * 6);
            assert!(m.terrain.apply_chunk(section, &[DIRT; 4096]));
            assert!(sealed(&m, origin));
        }
    }

    #[test]
    fn sealed_interior_opens_on_water_air_and_unknown_boundaries() {
        let mut m = Client3d::default();
        let origin = [-16, 0, -16];
        assert!(m.terrain.apply_chunk(origin, &[AIR; 4096]));
        assert!(terrain_chunk(&m, origin).vertices.is_empty());
        for x in [-32, -16, 0] {
            for z in [-32, -16, 0] {
                for y in [0, 16] {
                    assert!(m.terrain.apply_chunk([x, y, z], &[STONE; 4096]));
                }
            }
        }
        assert!(terrain_chunk(&m, origin).vertices.is_empty());
        m.terrain.set([0, 8, -8], WATER);
        m.terrain.set([-8, 16, -8], AIR);
        assert_eq!(terrain_chunk(&m, origin).vertices.len(), 12);
        m.terrain.unload_column([0, -1]);
        assert_eq!(terrain_chunk(&m, origin).vertices.len(), (256 + 1) * 6);
        m.terrain.set([-8, 8, -8], AIR);
        assert_eq!(terrain_chunk(&m, origin).vertices.len(), (256 + 1 + 6) * 6);
    }

    #[test]
    fn halo_matches_vertex_based_ao_and_bevels_with_fine_fallback() {
        let mut m = Client3d::default();
        let origin = [-16, 16, -16];
        assert!(m.terrain.apply_chunk(origin, &[AIR; 4096]));
        let key = DistantTileKey {
            origin: [0, -16],
            stride: 1,
        };
        assert!(m.distant.view(1, [-1, -1]));
        assert!(m.distant.insert(
            1,
            key,
            1,
            vec![STONE; distant_tile_block_count(key).unwrap()]
        ));
        for (p, b) in [
            ([-1, 31, -1], GRASS),
            ([-2, 30, -1], STONE),
            ([-1, 30, -2], WATER),
            ([-2, 31, -3], DIRT),
            ([-3, 30, -2], CHEST),
            ([-2, 29, -2], LEAVES),
        ] {
            m.terrain.set(p, b);
        }
        for loaded in [false, true, false] {
            if loaded {
                assert!(m.terrain.apply_chunk([0, 16, -16], &[AIR; 4096]));
            } else {
                m.terrain.unload_column([0, -1]);
            }
            let mut edge_seen = false;
            let mesh = terrain_sections(&m, origin, None, |p, _, neighbors, mask| {
                if p == [-1, 31, -1] {
                    assert_eq!(neighbors[1], if loaded { AIR } else { 255 });
                    assert_ne!(mask & 2, 0);
                    edge_seen = true;
                }
            });
            assert!(edge_seen);
            let opaque = |p| {
                let b = m.terrain.get(p);
                !matches!(
                    if b == 255 { m.distant.fine_block(p) } else { b },
                    AIR | WATER | 255
                )
            };
            // Reference the original position-based algorithm independently of
            // halo strides, UV orientation and packed count shortcuts.
            let (faces, remainder) = mesh.vertices.as_chunks::<6>();
            assert!(remainder.is_empty());
            for face in faces {
                let normal = face[0].normal.map(|n| n as i32);
                let cell: [i32; 3] = std::array::from_fn(|i| {
                    ((face[0].position[i] + face[1].position[i] - face[0].normal[i]) * 0.5).floor()
                        as i32
                });
                let mut packed = 0;
                let mut bevel = 0;
                for (k, (a, b)) in [(0, 2), (2, 1), (1, 4), (4, 0)].into_iter().enumerate() {
                    let mut sides = [false; 2];
                    let mut diagonal = cell;
                    let mut edge = cell;
                    let mut side = 0;
                    for axis in 0..3 {
                        diagonal[axis] += normal[axis];
                        if normal[axis] != 0 {
                            continue;
                        }
                        let delta = if face[a].position[axis] > cell[axis] as f32 {
                            1
                        } else {
                            -1
                        };
                        diagonal[axis] += delta;
                        let mut p = std::array::from_fn(|i| cell[i] + normal[i]);
                        p[axis] += delta;
                        sides[side] = opaque(p);
                        side += 1;
                        if face[a].position[axis] == face[b].position[axis] {
                            edge[axis] += delta;
                        }
                    }
                    let count = if sides == [true, true] {
                        3
                    } else {
                        u8::from(sides[0]) + u8::from(sides[1]) + u8::from(opaque(diagonal))
                    };
                    assert_eq!(face[a].occlusion, 1.0 - f32::from(count) * 0.18);
                    packed |= count << (2 * k);
                    if m.terrain.get(cell) != WATER && !opaque(edge) {
                        bevel |= 1 << k;
                    }
                }
                assert!(face
                    .iter()
                    .all(|v| v.face_occlusion == packed && v.bevel_mask == bevel));
            }
        }
    }

    #[test]
    fn contact_ao_crosses_negative_section_corners_and_clears_on_removal() {
        let mut m = Client3d::default();
        m.terrain = Grid::empty();
        for x in [-16, 0] {
            for z in [-16, 0] {
                assert!(m.terrain.apply_chunk([x, 0, z], &[AIR; 4096]));
            }
        }
        m.terrain.set([-1, 7, -1], STONE);
        let top_corner = |m: &Client3d| {
            terrain_chunk(m, [-16, 0, -16])
                .vertices
                .into_iter()
                .find(|v| v.normal == [0.0, 1.0, 0.0] && v.position == [0.0, 8.0, 0.0])
                .unwrap()
                .occlusion
        };
        assert_eq!(top_corner(&m), 1.0);
        m.terrain.set([0, 8, 0], STONE);
        assert!((top_corner(&m) - 0.82).abs() < 0.001);
        // The diagonal blocker touches only UV corner 3. Both triangles must
        // carry the complete face data, rather than interpolating packed bits.
        let mesh = terrain_chunk(&m, [-16, 0, -16]);
        let top: Vec<_> = mesh
            .vertices
            .iter()
            .filter(|v| v.normal == [0.0, 1.0, 0.0])
            .collect();
        assert_eq!(top.len(), 6);
        assert!(top.iter().all(|v| v.face_occlusion == 64));
        m.terrain.set([0, 8, -1], STONE);
        m.terrain.set([-1, 8, 0], STONE);
        assert!((top_corner(&m) - 0.46).abs() < 0.001);
        m.terrain.set([0, 8, 0], AIR);
        assert!((top_corner(&m) - 0.46).abs() < 0.001);
        m.terrain.set([0, 8, -1], WATER);
        m.terrain.set([-1, 8, 0], AIR);
        assert_eq!(top_corner(&m), 1.0);
    }

    #[test]
    fn bevels_only_round_exposed_edges_and_update_across_sections() {
        let mut m = Client3d::default();
        m.terrain = Grid::empty();
        m.terrain.set([15, 7, 8], STONE);
        let isolated = terrain_chunk(&m, [0, 0, 0]);
        assert!(isolated.vertices.iter().all(|v| v.bevel_mask == 15));
        m.terrain.set([16, 7, 8], STONE);
        let left = terrain_chunk(&m, [0, 0, 0]);
        let right = terrain_chunk(&m, [16, 0, 0]);
        assert!(left
            .vertices
            .iter()
            .filter(|v| v.normal == [0., 1., 0.])
            .all(|v| v.bevel_mask == 11));
        assert!(right
            .vertices
            .iter()
            .filter(|v| v.normal == [0., 1., 0.])
            .all(|v| v.bevel_mask == 14));
        m.terrain.set([16, 7, 8], AIR);
        assert!(terrain_chunk(&m, [0, 0, 0])
            .vertices
            .iter()
            .all(|v| v.bevel_mask == 15));
        m.terrain.set([15, 7, 8], WATER);
        assert!(terrain_chunk(&m, [0, 0, 0])
            .vertices
            .iter()
            .all(|v| v.bevel_mask == 0));
    }

    #[test]
    fn adjacent_chunks_cull_their_shared_faces() {
        let mut m = Client3d::default();
        m.terrain = Grid::empty();
        m.terrain.set([15, 7, 8], STONE);
        m.terrain.set([16, 7, 8], STONE);
        let left = terrain_chunk(&m, [0, 0, 0]);
        let right = terrain_chunk(&m, [16, 0, 0]);
        assert_eq!(left.vertices.len(), 5 * 6);
        assert_eq!(right.vertices.len(), 5 * 6);
        assert!(left.vertices.iter().all(|v| v.normal != [1.0, 0.0, 0.0]));
        assert!(right.vertices.iter().all(|v| v.normal != [-1.0, 0.0, 0.0]));
    }
}
