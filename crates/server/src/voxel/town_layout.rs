//! Town reservations and layouts. All coordinates are absolute, with Y on
//! the solid surface. Only roads and individual lots are graded.

mod cache;
mod candidate;
mod lots;
mod streets;
#[cfg(test)]
mod tests;

pub(crate) use cache::TownPlanner;
pub(crate) use candidate::TownCandidate;
use exa_model::WORLD_HEIGHT;
use std::collections::BTreeMap;

type Xz = [i32; 2];
type Xyz = [i32; 3];
type Road = BTreeMap<Xz, i32>;

/// Width in blocks. Divide absolute block coordinates with div_euclid
/// to locate neighboring candidates even outside town reservations.
pub(crate) const TOWN_REGION_EDGE: i32 = 192;
// Rotation of local +Z, in the same order as structures::rotate.
const FACING: [Xz; 4] = [[0, 1], [-1, 0], [0, -1], [1, 0]];

#[derive(Clone, Copy)]
pub(crate) struct TownSurface {
    pub height: i32,
    pub water: bool,
    /// Old exploration, existing structures or other non-buildable columns.
    pub protected: bool,
}

#[derive(Clone, Debug, PartialEq, Eq, serde::Serialize, serde::Deserialize)]
pub(crate) struct TownLayout {
    pub radius: i32,
    /// Unique cells including the full three-block width, ordered by (x, z).
    pub roads: Vec<Xyz>,
    pub exits: Vec<TownExit>,
    pub lots: Vec<TownLot>,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, serde::Serialize, serde::Deserialize)]
pub(crate) struct TownExit {
    /// Last centerline cell inside the town. For external routing reserve the
    /// town except this cell and its two lateral neighbors at the same Y.
    /// The next cell in the outward direction is untested.
    pub at: Xyz,
    pub outward: Xz,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, serde::Serialize, serde::Deserialize)]
pub(crate) enum BuildingUse {
    Home,
    Grocer,
    Clinic,
    Warehouse,
}

impl BuildingUse {
    // Inclusive template limits in local coordinates, including the roof and porch.
    pub(crate) const BACK_Z: i32 = -5;
    pub(crate) const FRONT_Z: i32 = 6;
    pub(crate) const ROOF_Y: i32 = 10;
    const MAX_HALF_WIDTH: i32 = 6;
    // Rotating a plot can put either dimension along the grading scan.
    const MAX_SPAN: usize = {
        let width = 2 * Self::MAX_HALF_WIDTH + 1;
        let depth = Self::FRONT_Z - Self::BACK_Z + 1;
        if width > depth {
            width as usize
        } else {
            depth as usize
        }
    };

    pub(crate) const fn half_width(self) -> i32 {
        match self {
            Self::Home | Self::Clinic => 5,
            Self::Grocer | Self::Warehouse => Self::MAX_HALF_WIDTH,
        }
    }

    pub fn template(self) -> &'static str {
        match self {
            Self::Home => "cottage",
            Self::Grocer => "grocer",
            Self::Clinic => "clinic",
            Self::Warehouse => "warehouse",
        }
    }
}

#[derive(Clone, Debug, PartialEq, Eq, serde::Serialize, serde::Deserialize)]
pub(crate) struct TownLot {
    pub usage: BuildingUse,
    /// Template origin and floor height. Rotate local [x,z] by [-z,x] per turn.
    pub origin: Xyz,
    pub rotation: u8,
    /// Inclusive bounds including roof and porch, all at origin.y.
    pub min: Xz,
    pub max: Xz,
    /// Threshold at local [0,0,4]. The next two blocks are the porch.
    pub entrance: Xyz,
    /// Adjacent to the porch, on the near lane of the street.
    pub street: Xyz,
}

fn offset([x, z]: Xz, [dx, dz]: Xz, n: i32) -> Xz {
    [x + dx * n, z + dz * n]
}

fn point([x, z]: Xz, y: i32) -> Xyz {
    [x, y, z]
}

// Local SplitMix64 stream. Use fixed-width draws even on 32-bit targets.
struct Draw(u64);

impl Draw {
    fn at(seed: u64, [x, z]: Xz) -> Self {
        let key = ((x as u32 as u64) << 32) | z as u32 as u64;
        Self(seed ^ key.wrapping_mul(0xd6e8feb86659fd93))
    }

    fn below(&mut self, n: u64) -> u64 {
        self.0 = self.0.wrapping_add(0x9e3779b97f4a7c15);
        let mut v = self.0;
        v = (v ^ (v >> 30)).wrapping_mul(0xbf58476d1ce4e5b9);
        v = (v ^ (v >> 27)).wrapping_mul(0x94d049bb133111eb);
        (v ^ (v >> 31)) % n
    }

    fn shuffle<T>(&mut self, values: &mut [T]) {
        for i in (1..values.len()).rev() {
            let j = self.below(i as u64 + 1) as usize;
            values.swap(i, j);
        }
    }
}

/// Pass a stable read-only snapshot of natural terrain and prior protection
/// (None for unavailable ground). Never feed back this plan's own exploration.
/// At most 9,846 calls: two 159x3 trunk attempts, six 78x3 branches and
/// 48 plots of at most 13x12. Reject failed strips/plots atomically. If no
/// through street, no side street or fewer than eight lots fit, skip the site.
pub(crate) fn plan_town(
    seed: u64,
    center: Xz,
    mut sample: impl FnMut(Xz) -> Option<TownSurface>,
) -> Option<TownLayout> {
    let (radius, mut rng) = candidate::site_draw(seed, center)?;
    let mut ground = |p: Xz| {
        if (0..2).any(|i| (p[i] - center[i]).abs() > radius) {
            return None;
        }
        let s = sample(p)?;
        // Leave space for the tallest cottage roof at +10.
        (!s.water && !s.protected && (1..WORLD_HEIGHT - BuildingUse::ROOF_Y).contains(&s.height))
            .then_some(s.height)
    };

    let streets = streets::plan_streets(center, radius, &mut rng, &mut ground)?;
    let lots = lots::plan_lots(&streets, &mut rng, &mut ground)?;
    Some(TownLayout {
        radius,
        roads: streets
            .roads
            .into_iter()
            .map(|(p, y)| point(p, y))
            .collect(),
        exits: streets.exits,
        lots,
    })
}
