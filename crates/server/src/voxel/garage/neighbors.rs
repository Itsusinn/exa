//! Dynamic obstacles for one synchronous vehicle operation. Recollect after
//! any intervening world change, even within the same simulation tick.
use super::{column_at, valid_position, Grid, Outcome, VehicleId, VoxelWorld, BLOCK_REACH};
use exa_simulation::{
    equipment::CollisionBox,
    vehicle::{Neighborhood, LENGTH, WIDTH},
};

#[cfg(test)]
mod fixture;
#[cfg(test)]
mod journey;
#[cfg(test)]
mod regression;
#[cfg(test)]
mod tests;

// From the operator: allow a ray to the near corner, the whole rotated
// diagonal, cell snapping, eye height and blocker radius. From the vehicle:
// even a boosted tick (0.35 m total, up to two half-metre rises), rotation
// (corner radius < 1.31 m), rider (2.05 m high), and every transfer corridor
// (feet within 2 m) fit with room to spare. Do not truncate any local list.
const RANGE: f32 = BLOCK_REACH + LENGTH + WIDTH + 3.;

pub(in crate::voxel) struct Neighbors {
    pub(in crate::voxel) actors: Vec<[f32; 3]>,
    vehicles: Vec<CollisionBox>,
}

impl Neighbors {
    pub(in crate::voxel) fn view<'a>(&'a self, map: &'a Grid) -> Neighborhood<'a> {
        Neighborhood {
            map,
            actors: &self.actors,
            vehicles: &self.vehicles,
        }
    }
}

impl VoxelWorld {
    /// Supply authoritative operator feet for aiming or the current vehicle
    /// centre for a driving tick or exit. Exclude only the selected vehicle
    /// (none for placement). The caller owns permission and revision checks.
    pub(in crate::voxel) fn vehicle_neighbors(
        &self,
        center: [f32; 3],
        operator: u32,
        target: Option<VehicleId>,
    ) -> Outcome<Neighbors> {
        if !valid_position(center) {
            return Err(super::access::UNAVAILABLE);
        }
        let roster = self.frontier.roster.as_ref().ok_or("居民状态不可用。")?;
        let fleet = &self.frontier.fleet;
        let area = CollisionBox {
            min: center.map(|v| v - RANGE),
            max: center.map(|v| v + RANGE),
        };
        let mut actors = Vec::new();
        // Same live player set as pedestrian movement. A seated player's
        // last walking position can be stale even if their car is far away.
        for (&id, p) in &self.players {
            if id != operator
                && p.character.hp > 0
                && fleet.driven_by(id).is_none()
                && [0, 2]
                    .iter()
                    .all(|&i| (p.character.body.position[i] - center[i]).abs() <= RANGE)
            {
                actors.push(p.character.body.position);
            }
        }
        actors.extend(
            self.npcs
                .nearby(center, RANGE)
                .map(|(_, n)| n.body.position),
        );

        // The whole patrol stays in its home column, including during sleep.
        let [x0, z0] = column_at(area.min);
        let [x1, z1] = column_at(area.max);
        let columns = (x0..=x1).flat_map(|x| (z0..=z1).map(move |z| [x, z]));
        for id in roster.nearby(columns) {
            let patrol = roster.patrol(id).ok_or("居民位置不可用。")?;
            actors.push(patrol.facts().position);
        }
        Ok(Neighbors {
            actors,
            vehicles: fleet.obstacles(area, target).collect(),
        })
    }
}
