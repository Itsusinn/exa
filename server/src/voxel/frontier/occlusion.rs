//! One authoritative query at a time. Only the result of the query
//! may escape, never a view carried over to the next command or tick.
use super::{GameMode, Grid, Restored};
use exa_protocol::{column_at, valid_column, valid_position, CHUNK_EDGE};
use exa_simulation::{equipment::CollisionBox, targeting::frontier::Obstacles, EYE_HEIGHT};

#[cfg(test)]
mod tests;

impl Restored {
    /// Covers the 4.5 m crosshair and port segments, and every part of a
    /// container whose centre is within 3.5 m. Never size this from a packet.
    pub(in crate::voxel) fn with_interaction<T>(
        &self,
        mode: GameMode,
        viewer: u32,
        feet: [f32; 3],
        query: impl FnOnce(Obstacles<'_>) -> T,
    ) -> Option<T> {
        let eye = [feet[0], feet[1] + EYE_HEIGHT, feet[2]];
        if !valid_position(feet) || !valid_position(eye) {
            return None;
        }
        let area = CollisionBox {
            min: eye.map(|x| x - 5.),
            max: eye.map(|x| x + 5.),
        };
        self.with_local_obstacles(mode, viewer, area, query)
    }

    /// Callers supply a finite, bounded box covering the complete query.
    /// The participant is the viewer for interactions or the target for NPC sight.
    pub(in crate::voxel) fn with_local_obstacles<T>(
        &self,
        mode: GameMode,
        participant: u32,
        area: CollisionBox,
        query: impl FnOnce(Obstacles<'_>) -> T,
    ) -> Option<T> {
        let mut residents = Vec::new();
        match (mode, &self.roster) {
            (GameMode::Sandbox, None) => {}
            (GameMode::Survival, Some(roster)) => {
                // The entire patrol stays inside home. Include the lower
                // neighbour at an exact seam, even in negative coordinates.
                let [x0, z0] =
                    [0, 2].map(|i| (area.min[i].ceil() as i32 - 1).div_euclid(CHUNK_EDGE));
                let [x1, z1] = column_at(area.max);
                let columns = (x0..=x1)
                    .flat_map(|x| (z0..=z1).map(move |z| [x, z]))
                    .filter(|&column| valid_column(column));
                for id in roster.nearby(columns) {
                    residents.push(roster.patrol(id)?.facts().position);
                }
            }
            // Registration initializes even an empty survival roster.
            _ => return None,
        }

        // An occupied seat is already represented by Fleet. For the participant's
        // own seat exclude only the driver, retaining the chassis.
        let own = self.fleet.driven_by(participant);
        let vehicles: Vec<_> = self
            .fleet
            .obstacles(area, own.map(|v| v.id))
            .chain(own.map(|v| v.state.pose.bounds()))
            .collect();
        Some(query(Obstacles::new(&vehicles, &residents)?))
    }

    pub(in crate::voxel) fn container_reachable(
        &self,
        mode: GameMode,
        viewer: u32,
        grid: &Grid,
        feet: [f32; 3],
        target: [i32; 3],
    ) -> bool {
        self.with_interaction(mode, viewer, feet, |view| {
            view.container_reachable(grid, feet, target)
        }) == Some(true)
    }
}
