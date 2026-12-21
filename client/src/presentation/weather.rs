//! Weather and footsteps sample real near blocks only. Never fill unknown columns from distant data or generation.
use crate::session::Model;
use exa_protocol::{AIR, BIRCH_LEAVES, ICE, LEAVES, PINE_LEAVES, SNOW, WATER, WORLD_HEIGHT};

pub const SIDE: usize = 33;
const AREA: usize = SIDE * SIDE;

#[derive(Debug)]
pub struct Surface {
    pub origin: [i32; 2],
    /// Rows follow Z and columns follow X. Use -1 for unknown, 0 for air and positive values for the top of the highest non-air block.
    pub heights: [i32; AREA],
    /// Divide coverage by the full sample area. Unknown columns contribute no coverage.
    pub forest: f64,
    pub water: f64,
    pub cold: f64,
    pub floor_id: String,
}

impl Surface {
    pub fn height(&self, x: i32, z: i32) -> Option<i32> {
        let dx = x.wrapping_sub(self.origin[0]) as usize;
        let dz = z.wrapping_sub(self.origin[1]) as usize;
        if dx >= SIDE || dz >= SIDE {
            return None;
        }
        let y = self.heights[dz * SIDE + dx];
        (y >= 0).then_some(y)
    }
}

/// The Y coordinate of feet identifies the block underfoot. Query material independently of unknown overhead blocks.
pub fn sample(model: &Model, feet: [i32; 3]) -> Option<Surface> {
    let [x, _, z] = feet;
    if !model.ready || !exa_protocol::valid_voxel([x, 0, z]) {
        return None;
    }
    let origin = [x - 16, z - 16];
    let mut heights = [-1; AREA];
    let (mut forest, mut water, mut cold) = (0, 0, 0);
    for (out, (height, block)) in heights
        .iter_mut()
        .zip(surfaces(model, origin[0], origin[1]))
    {
        *out = height;
        match block {
            LEAVES | BIRCH_LEAVES | PINE_LEAVES => forest += 1,
            WATER => water += 1,
            SNOW | ICE => cold += 1,
            _ => {}
        }
    }
    let floor = model.terrain.get(feet);
    let floor_id = if floor == WATER {
        "exa:water"
    } else {
        model
            .item_registry
            .as_ref()
            .and_then(|r| r.block_item_id(floor))
            .unwrap_or("")
    };
    let fraction = |count: i32| f64::from(count) / AREA as f64;
    Some(Surface {
        origin,
        heights,
        forest: fraction(forest),
        water: fraction(water),
        cold: fraction(cold),
        floor_id: floor_id.to_owned(),
    })
}

// Span three chunks per axis. Require all eight sections in a column even below a roof.
fn surfaces(model: &Model, x0: i32, z0: i32) -> [(i32, u8); SIDE * SIDE] {
    let mut result = [(-1, AIR); SIDE * SIDE];
    let mut stack = Vec::with_capacity((WORLD_HEIGHT / 16) as usize);
    for cz in (z0 & !15..=z0 + 32).step_by(16) {
        'chunk: for cx in (x0 & !15..=x0 + 32).step_by(16) {
            stack.clear();
            for y in (0..WORLD_HEIGHT).step_by(16).rev() {
                let Some(section) = model.terrain.blocks.get(&[cx, y, cz]) else {
                    continue 'chunk;
                };
                stack.push((y, section));
            }
            for z in cz.max(z0)..(cz + 16).min(z0 + 33) {
                for x in cx.max(x0)..(cx + 16).min(x0 + 33) {
                    let index = (z - z0) as usize * SIDE + (x - x0) as usize;
                    let offset = (x - cx + 16 * (z - cz)) as usize;
                    result[index] = (0, AIR);
                    'height: for &(y, section) in &stack {
                        for dy in (0..16).rev() {
                            let block = section[offset + dy * 256];
                            if block != AIR {
                                result[index] = (y + dy as i32 + 1, block);
                                break 'height;
                            }
                        }
                    }
                }
            }
        }
    }
    result
}

#[cfg(test)]
mod tests {
    use super::*;
    fn reference(model: &Model, x: i32, z: i32) -> Option<(i32, u8)> {
        let offset = (x.rem_euclid(16) + 16 * z.rem_euclid(16)) as usize;
        let mut top = (0, AIR);
        for y in (0..WORLD_HEIGHT).step_by(16).rev() {
            let section = model.terrain.blocks.get(&[x & !15, y, z & !15])?;
            if top.0 == 0 {
                for dy in (0..16).rev() {
                    let block = section[offset + dy * 256];
                    if block != AIR {
                        top = (y + dy as i32 + 1, block);
                        break;
                    }
                }
            }
        }
        Some(top)
    }

    fn surface(model: &Model, x: i32, z: i32) -> Option<(i32, u8)> {
        let top = surfaces(model, x, z)[0];
        (top.0 >= 0).then_some(top)
    }

    #[test]
    fn weather_surface_tracks_reference_across_nine_chunks_and_edits() {
        let mut model = Model::default();
        for cz in [-32, -16, 0] {
            for cx in [-16, 0, 16] {
                for y in (0..WORLD_HEIGHT).step_by(16) {
                    assert!(model.terrain.apply_chunk([cx, y, cz], &[AIR; 4096]));
                }
                for z in cz..cz + 16 {
                    for x in cx..cx + 16 {
                        let y = (x * 7 + z * 31).rem_euclid(WORLD_HEIGHT);
                        model
                            .terrain
                            .set([x, y, z], if x < 0 { ICE } else { WATER });
                    }
                }
            }
        }
        let compare = |model: &Model| {
            for (x0, z0) in [(-15, -17), (-16, -32), (-1, -29)] {
                for (i, cell) in surfaces(model, x0, z0).into_iter().enumerate() {
                    let x = x0 + (i % SIDE) as i32;
                    let z = z0 + (i / SIDE) as i32;
                    assert_eq!(
                        cell,
                        reference(model, x, z).unwrap_or((-1, AIR)),
                        "at {x},{z}"
                    );
                }
            }
        };
        compare(&model);
        model.terrain.set([0, 127, -1], SNOW);
        model.terrain.blocks.remove(&[0, 0, -16]);
        model.terrain.set([-1, 126, 0], LEAVES);
        compare(&model);
        model.terrain.unload_column([-1, 0]);
        compare(&model);
    }

    #[test]
    fn weather_surface_tracks_signed_edits_and_missing_sections() {
        let mut model = Model::default();
        for y in (0..WORLD_HEIGHT).step_by(16) {
            assert!(model.terrain.apply_chunk([-16, y, 0], &[AIR; 4096]));
        }
        assert_eq!(surface(&model, -1, 2), Some((0, AIR)));
        assert_eq!(surface(&model, 0, 2), None);
        for (y, block) in [(4, WATER), (12, LEAVES), (17, ICE), (127, SNOW)] {
            model.terrain.set([-1, y, 2], block);
            assert_eq!(surface(&model, -1, 2), Some((y + 1, block)));
        }
        model.terrain.set([-1, 127, 2], AIR);
        assert_eq!(surface(&model, -1, 2), Some((18, ICE)));
        model.terrain.unload_column([-1, 0]);
        assert_eq!(surface(&model, -1, 2), None);
    }

    #[test]
    fn known_floor_and_unknown_roof_are_independent() {
        let mut m = Model::default();
        let feet = [-1, 5, -1];
        assert!(sample(&m, feet).is_none());
        m.ready = true;
        assert!(sample(&m, [i32::MAX, 0, 0]).is_none());
        for y in (0..WORLD_HEIGHT).step_by(16) {
            assert!(m.terrain.apply_chunk([-16, y, -16], &[AIR; 4096]));
        }
        m.terrain.set(feet, WATER);
        for (i, block) in [ICE, SNOW, LEAVES, PINE_LEAVES, BIRCH_LEAVES]
            .into_iter()
            .enumerate()
        {
            m.terrain.set([-2 - i as i32, 7, -1], block);
        }
        let s = sample(&m, feet).unwrap();
        assert_eq!(s.origin, [-17, -17]);
        assert_eq!(s.height(-1, -1), Some(6));
        assert_eq!(s.height(-16, -16), Some(0));
        assert_eq!(s.height(0, 0), None);
        assert_eq!(s.height(-18, -1), None);
        assert_eq!(s.height(16, -1), None);
        assert_eq!(s.floor_id, "exa:water");
        assert_eq!(s.water, 1.0 / 1089.0);
        assert_eq!(s.cold, 2.0 / 1089.0);
        assert_eq!(s.forest, 3.0 / 1089.0);
        m.terrain.blocks.remove(&[-16, 16, -16]);
        let s = sample(&m, feet).unwrap();
        assert_eq!(s.height(-1, -1), None);
        assert_eq!(s.floor_id, "exa:water");
        assert_eq!((s.cold, s.water, s.forest), (0., 0., 0.));
    }
}
