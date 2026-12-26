//! Near terrain and public scene subscriptions share a clipped column rectangle.
use super::{column_at, valid_column, CHUNK_EDGE, WORLD_LIMIT};
use std::ops::Range;

pub const VIEW_RADIUS: i32 = 3;
pub const MAX_LOADED_COLUMNS: usize = ((2 * VIEW_RADIUS + 1) as usize).pow(2);

/// A nonempty near subscription in signed column coordinates, independent of
/// which columns have actually arrived or been acknowledged for rendering.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct NearColumns {
    first: [i32; 2],
    end: [i32; 2],
}

impl NearColumns {
    pub fn around(center: [i32; 2]) -> Option<Self> {
        if !valid_column(center) {
            return None;
        }
        let limit = WORLD_LIMIT / CHUNK_EDGE;
        Some(Self {
            first: center.map(|v| (v - VIEW_RADIUS).max(-limit)),
            end: center.map(|v| (v + VIEW_RADIUS + 1).min(limit)),
        })
    }

    /// Falling below ground does not end the horizontal subscription.
    pub fn at(position: [f32; 3]) -> Option<Self> {
        if !position.into_iter().all(f32::is_finite) {
            return None;
        }
        Self::around(column_at(position))
    }

    /// Half-open X and Z ranges.
    pub fn ranges(self) -> [Range<i32>; 2] {
        std::array::from_fn(|axis| self.first[axis]..self.end[axis])
    }

    #[inline]
    pub fn contains(self, [x, z]: [i32; 2]) -> bool {
        self.first[0] <= x && x < self.end[0] && self.first[1] <= z && z < self.end[1]
    }

    pub fn column_count(self) -> usize {
        let [xs, zs] = self.ranges();
        xs.len() * zs.len()
    }

    /// Lexicographic order for spatial queries. The authority schedules
    /// terrain separately by distance from the viewer.
    pub fn columns(self) -> impl Iterator<Item = [i32; 2]> {
        let [xs, zs] = self.ranges();
        xs.flat_map(move |x| zs.clone().map(move |z| [x, z]))
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn clipped_ranges_match_filtered_offsets_including_both_world_limits() {
        let edge = WORLD_LIMIT / CHUNK_EDGE;
        let centers = [-edge, -edge + 1, -1, 0, edge - 3, edge - 1];
        for x in centers {
            for z in centers {
                let view = NearColumns::around([x, z]).unwrap();
                let mut expected = Vec::new();
                for dx in -VIEW_RADIUS - 1..=VIEW_RADIUS + 1 {
                    for dz in -VIEW_RADIUS - 1..=VIEW_RADIUS + 1 {
                        let p = [x + dx, z + dz];
                        let inside = valid_column(p) && dx.abs().max(dz.abs()) <= VIEW_RADIUS;
                        assert_eq!(view.contains(p), inside);
                        if inside {
                            expected.push(p);
                        }
                    }
                }
                assert_eq!(view.column_count(), expected.len());
                assert!(view.columns().eq(expected));
            }
        }
        assert_eq!(
            NearColumns::around([0; 2]).unwrap().column_count(),
            MAX_LOADED_COLUMNS
        );
        assert_eq!(super::super::MAX_LOADED_SECTIONS, 392);
    }

    #[test]
    fn invalid_centers_are_rejected_before_arithmetic_and_falls_keep_the_horizontal_view() {
        for n in [i32::MIN, -2049, 2048, i32::MAX] {
            assert!(NearColumns::around([n, 0]).is_none());
            assert!(NearColumns::around([0, n]).is_none());
        }
        assert_eq!(
            NearColumns::at([-0.5, -1., 16.]),
            NearColumns::around([-1, 1])
        );
        assert!(NearColumns::at([-32768., 0., 0.]).is_some());
        for p in [
            [32768., 0., 0.],
            [0., f32::NAN, 0.],
            [0., 1., f32::INFINITY],
        ] {
            assert!(NearColumns::at(p).is_none());
        }
    }
}
