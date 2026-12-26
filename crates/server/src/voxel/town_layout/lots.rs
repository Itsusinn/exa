//! Draw frontages in street order and commit only complete, buildable lots.

use super::streets::{Street, StreetPlan};
use super::{offset, point, BuildingUse, Draw, Road, TownLot, Xz, FACING};

const MIN_LOTS: usize = 8;
const MAX_LOT_TRIES: usize = 48;

pub(super) fn plan_lots(
    plan: &StreetPlan,
    rng: &mut Draw,
    ground: &mut impl FnMut(Xz) -> Option<i32>,
) -> Option<Vec<TownLot>> {
    let candidates = frontages(&plan.streets, rng);
    let target = MIN_LOTS + rng.below(11) as usize;
    let mut lots = Vec::with_capacity(target);
    for candidate in candidates.into_iter().take(MAX_LOT_TRIES) {
        let usage = next_use(lots.len(), rng);
        if let Some(lot) = candidate.fit(usage, &plan.roads, &lots, ground) {
            lots.push(lot);
            if lots.len() == target {
                break;
            }
        }
    }
    (lots.len() >= MIN_LOTS).then_some(lots)
}

fn frontages(streets: &[Street], rng: &mut Draw) -> Vec<Frontage> {
    let mut candidates = Vec::new();
    for street in streets {
        for turn in street.sides() {
            let mut d = 7 + rng.below(5) as i32;
            while d < street.length - 7 {
                candidates.push(Frontage {
                    street: offset(street.at(d), FACING[turn], -1),
                    turn,
                });
                d += 15 + rng.below(4) as i32;
            }
        }
    }
    rng.shuffle(&mut candidates);
    candidates
}

// Required uses advance only on success. Later attempts draw a fresh use
// even when the chosen plot will be rejected.
fn next_use(accepted: usize, rng: &mut Draw) -> BuildingUse {
    use BuildingUse::*;
    match accepted {
        0 => Home,
        1 => Grocer,
        2 => Clinic,
        3 => Warehouse,
        _ => [Home, Home, Home, Home, Grocer, Warehouse][rng.below(6) as usize],
    }
}

struct Frontage {
    street: Xz,
    turn: usize,
}

impl Frontage {
    fn fit(
        self,
        usage: BuildingUse,
        roads: &Road,
        lots: &[TownLot],
        ground: &mut impl FnMut(Xz) -> Option<i32>,
    ) -> Option<TownLot> {
        let front = FACING[self.turn];
        let side = FACING[(self.turn + 1) % 4];
        let y = *roads.get(&self.street)?;
        let origin = offset(self.street, front, -7);
        // Exact template envelopes in templates.json: z=-5..6 including
        // overhangs. Include the full front canopy.
        let half = match usage {
            BuildingUse::Home | BuildingUse::Clinic => 5,
            BuildingUse::Grocer | BuildingUse::Warehouse => 6,
        };
        let a = offset(offset(origin, front, -5), side, -half);
        let b = offset(offset(origin, front, 6), side, half);
        let min = [a[0].min(b[0]), a[1].min(b[1])];
        let max = [a[0].max(b[0]), a[1].max(b[1])];
        if lots
            .iter()
            .any(|lot| (0..2).all(|i| min[i] <= lot.max[i] + 1 && max[i] + 1 >= lot.min[i]))
        {
            return None;
        }
        // A low total relief can still hide a cliff or hole. Check both
        // horizontal neighbors in a single pass over the rotated footprint.
        let mut previous = [y; 13];
        for x in min[0]..=max[0] {
            let mut last = None::<i32>;
            for z in min[1]..=max[1] {
                if roads.contains_key(&[x, z]) {
                    return None;
                }
                let h = ground([x, z])?;
                let i = (z - min[1]) as usize;
                if h.abs_diff(y) > 2
                    || (x > min[0] && h.abs_diff(previous[i]) > 1)
                    || last.is_some_and(|p| h.abs_diff(p) > 1)
                {
                    return None;
                }
                previous[i] = h;
                last = Some(h);
            }
        }
        Some(TownLot {
            usage,
            origin: point(origin, y),
            rotation: self.turn as u8,
            min,
            max,
            entrance: point(offset(origin, front, 4), y),
            street: point(self.street, y),
        })
    }
}
