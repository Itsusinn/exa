//! Locate reservations without consulting terrain or the world snapshot.

use super::{Draw, Xz, TOWN_REGION_EDGE};
use exa_model::{CHUNK_EDGE, WORLD_LIMIT};

const MAX_RADIUS: i32 = 79;

/// Geometric reservation only. Terrain or frozen exclusions may still veto
/// the whole town. The region, not the perturbed center, is its lookup key.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) struct TownCandidate {
    pub region: Xz,
    pub center: Xz,
    pub radius: i32,
}

impl TownCandidate {
    pub(super) fn locate(seed: u64, region: Xz) -> Option<Self> {
        let valid = (-WORLD_LIMIT).div_euclid(TOWN_REGION_EDGE)
            ..=(WORLD_LIMIT - 1).div_euclid(TOWN_REGION_EDGE);
        if !region.iter().all(|v| valid.contains(v)) {
            return None;
        }
        // Independent stream, at most +/-12 blocks from the midpoint. Even
        // radius 79 leaves at least four untouched blocks on every side.
        const JITTER: i32 = TOWN_REGION_EDGE / 2 - MAX_RADIUS - 5;
        let mut rng = Draw::at(seed ^ 0x6ed9_eba1_45c7_b803, region);
        let center = region.map(|v| {
            v * TOWN_REGION_EDGE + TOWN_REGION_EDGE / 2 - JITTER
                + rng.below((JITTER * 2 + 1) as u64) as i32
        });
        let (radius, _) = site_draw(seed, center)?;
        Some(Self {
            region,
            center,
            radius,
        })
    }

    // Reservations stay in one region, and a region spans whole columns.
    pub(super) fn for_column(seed: u64, column: Xz) -> Option<Self> {
        let site = Self::locate(
            seed,
            column.map(|v| v.div_euclid(TOWN_REGION_EDGE / CHUNK_EDGE)),
        )?;
        let [min, max] = site.bounds();
        (0..2)
            .all(|i| {
                (min[i].div_euclid(CHUNK_EDGE)..=max[i].div_euclid(CHUNK_EDGE)).contains(&column[i])
            })
            .then_some(site)
    }

    /// Inclusive block bounds. Convert both corners with div_euclid(CHUNK_EDGE)
    /// when testing old columns, including any partially covered ones.
    pub fn bounds(self) -> [Xz; 2] {
        [
            self.center.map(|v| v - self.radius),
            self.center.map(|v| v + self.radius),
        ]
    }
}

// The reservation and plan must consume exactly the same first draw.
pub(super) fn site_draw(seed: u64, center: Xz) -> Option<(i32, Draw)> {
    let mut rng = Draw::at(seed, center);
    let radius = 48 + rng.below((MAX_RADIUS - 48 + 1) as u64) as i32;
    center
        .iter()
        .all(|&v| (-WORLD_LIMIT + radius..WORLD_LIMIT - radius).contains(&v))
        .then_some((radius, rng))
}
