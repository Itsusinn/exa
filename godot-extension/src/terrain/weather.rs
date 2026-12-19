use super::GameBridge;
use exa_client::session::Model;
use exa_protocol::{AIR, BIRCH_LEAVES, ICE, LEAVES, PINE_LEAVES, SNOW, WATER, WORLD_HEIGHT};
use godot::prelude::*;

const SIDE: usize = 33;

// The 33x33 footprint intersects exactly three chunks along each axis.
// Resolve the complete stack before sampling even the first cell. A gap
// anywhere below a visible roof still makes the whole stack unknown.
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
#[godot_api(secondary)]
impl GameBridge {
    #[func]
    fn weather_sample(&self, feet: Vector3i) -> VarDictionary {
        let m = &self.session.model;
        if !m.ready || !exa_protocol::valid_voxel([feet.x, 0, feet.z]) {
            return VarDictionary::new();
        }
        let mut heights = Vec::with_capacity(SIDE * SIDE);
        let (mut forest, mut water, mut cold) = (0, 0, 0);
        for (height, block) in surfaces(m, feet.x - 16, feet.z - 16) {
            heights.push(height);
            match block {
                LEAVES | BIRCH_LEAVES | PINE_LEAVES => forest += 1,
                WATER => water += 1,
                SNOW | ICE => cold += 1,
                _ => {}
            }
        }
        let floor = m.terrain.get([feet.x, feet.y, feet.z]);
        let floor_id = if floor == WATER {
            "exa:water"
        } else {
            m.item_registry
                .as_ref()
                .and_then(|r| r.block_item_id(floor))
                .unwrap_or("")
        };
        // Fractions of nearby visible surfaces, not biome or climate data.
        let fraction = |count: i32| f64::from(count) / (33.0 * 33.0);
        vdict! {
            "origin" => Vector2i::new(feet.x - 16, feet.z - 16),
            "heights" => &PackedInt32Array::from(heights.as_slice()).to_variant(),
            "forest" => fraction(forest), "water" => fraction(water),
            "cold" => fraction(cold), "floor_id" => floor_id
        }
    }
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
}
