//! R3 treads have half-cell boundaries in both horizontal axes. Visit
//! every intersected patch, including arbitrarily thin edge overlaps.
use super::{Blocked, CollisionBox, Neighborhood};
use exa_model::{
    block::{valid_block, AIR, CHEST, GRAVEL, PLANK, WATER},
    furniture::{block_parts, road_step},
};

#[derive(Clone, Copy)]
struct Surface {
    top: f32,
    block: u8,
}

impl Surface {
    fn joins(self, other: Self) -> bool {
        let (low, high) = if self.top < other.top {
            (self, other)
        } else {
            (other, self)
        };
        low.top == high.top
            || (high.top - low.top == 0.5
                && (road_step(high.block)
                    || (road_step(low.block) && matches!(high.block, GRAVEL | PLANK))))
    }
}

impl Neighborhood<'_> {
    /// Patch coordinates are in half-metres. The top may rise by at most
    /// half a metre. The trailing end can still be on the lower road.
    fn surface(&self, x: i32, z: i32, hint: f32) -> Result<Surface, Blocked> {
        let start = hint.floor() as i32;
        for y in ((start - 2).max(0)..=start).rev() {
            let cell = [x.div_euclid(2), y, z.div_euclid(2)];
            let block = self.map.get(cell);
            match block {
                AIR => continue,
                WATER => return Err(Blocked::Water),
                _ if !valid_block(block) => return Err(Blocked::Unknown),
                CHEST => return Err(Blocked::Terrain),
                _ => {}
            }
            let top = if let Some(parts) = block_parts(block) {
                if !road_step(block) {
                    return Err(Blocked::Terrain);
                }
                let centre = [x as f32 * 0.5 + 0.25, 0., z as f32 * 0.5 + 0.25];
                let Some(height) = parts.iter().find_map(|part| {
                    let (min, max) = part.bounds_at(cell);
                    [0, 2]
                        .iter()
                        .all(|&i| (min[i]..max[i]).contains(&centre[i]))
                        .then_some(max[1])
                }) else {
                    continue;
                };
                height
            } else {
                y as f32 + 1.
            };
            if top > hint + 0.5 {
                return Err(Blocked::Riser);
            }
            return Ok(Surface { top, block });
        }
        Err(Blocked::Unsupported)
    }

    /// The vehicle stays level on the highest contact. Allow one complete
    /// stair across its length, but never a vertical one-block discontinuity.
    /// The standing footprint must have a single level of support.
    pub(super) fn ground(
        &self,
        area: CollisionBox,
        hint: f32,
        standing: bool,
    ) -> Result<f32, Blocked> {
        super::in_world(area)?;
        let patches =
            |i: usize| (area.min[i] * 2.).floor() as i32..(area.max[i] * 2.).ceil() as i32;
        let mut low = f32::INFINITY;
        let mut high = f32::NEG_INFINITY;
        // Largest swept width < 3 m, plus a partial patch at either edge.
        let mut previous_row = [None; 8];
        for z in patches(2) {
            let mut left = None;
            for (i, x) in patches(0).enumerate() {
                let surface = self.surface(x, z, hint)?;
                for neighbor in [left, previous_row[i]].into_iter().flatten() {
                    if !surface.joins(neighbor) {
                        return Err(Blocked::Riser);
                    }
                }
                left = Some(surface);
                previous_row[i] = left;
                low = low.min(surface.top);
                high = high.max(surface.top);
            }
        }
        if high - low > 1. || (standing && high != low) || (hint - high).abs() > 0.5 {
            return Err(Blocked::Unsupported);
        }
        Ok(high)
    }
}
