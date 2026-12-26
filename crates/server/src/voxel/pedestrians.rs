//! One authoritative pedestrian step. The caller supplies ordinary actors
//! (no seated players) from the live NPC index and the tick's walking players.
//! Query the other two indices here, immediately before each individual sweep.
use super::{npcs::Npcs, survivors::actor_bounds, Body, Grid, PlayerInput, VoxelWorld};
use crate::frontier_data::Restored;
use exa_protocol::column_at;
use exa_simulation::{
    step_player_with_frontier,
    vehicle::pedestrian::{sweep_bounds, FrontierObstacles, VehicleObstacles},
    Mobility,
};

#[cfg(test)]
mod tests;

/// Walking players are captured before the first move and updated in
/// simulation order. Only the allocation for each query is reusable; NPC
/// positions come from the live index, including crossings in this tick.
#[derive(Default)]
pub(super) struct Occupants {
    walkers: Vec<(u32, [f32; 3])>,
    obstacles: Vec<[f32; 3]>,
}

impl Occupants {
    pub(super) fn capture(world: &VoxelWorld) -> Self {
        let walkers = world
            .players
            .iter()
            .filter(|&(&id, p)| p.character.hp > 0 && world.frontier.fleet.driven_by(id).is_none())
            .map(|(&id, p)| (id, p.character.body.position))
            .collect();
        Self {
            walkers,
            obstacles: Vec::new(),
        }
    }

    pub(super) fn move_player(&mut self, id: u32, position: [f32; 3]) {
        if let Some((_, point)) = self.walkers.iter_mut().find(|(other, _)| *other == id) {
            *point = position;
        }
    }

    pub(super) fn obstacles_for(&mut self, npcs: &Npcs, id: u32, body: &Body) -> &[[f32; 3]] {
        // Rapier filters by desired.length() + 0.52 + two radii. Ordinary
        // fall, jump and sprint fit 2 m. Include restored upward velocities too.
        let range = 2. + exa_simulation::vehicle::pedestrian::rise_bound(body);
        self.obstacles.clear();
        self.obstacles.extend(
            self.walkers
                .iter()
                .filter(|a| a.0 != id)
                .map(|a| a.1)
                .chain(
                    npcs.nearby(body.position, range)
                        .filter(|(_, n)| n.actor.id != id)
                        .map(|(_, n)| n.body.position),
                ),
        );
        &self.obstacles
    }
}

pub(super) fn step(
    body: &mut Body,
    input: PlayerInput,
    flying: bool,
    map: &Grid,
    actors: &[[f32; 3]],
    mobility: Mobility,
    frontier: &Restored,
) {
    let area = sweep_bounds(body);
    let poses = frontier
        .fleet
        .nearby(area)
        .map(|v| (v.state.pose, v.driver.is_some()));
    let vehicles = match VehicleObstacles::new(poses) {
        Ok(snapshot) => snapshot,
        Err(error) => {
            tracing::error!(?error, "invalid vehicle occupancy during pedestrian step");
            return;
        }
    };
    let mut residents = Vec::new();
    if let Some(roster) = &frontier.roster {
        // B3b keeps the whole body inside its home, even when asleep.
        let [x0, z0] = column_at(area.min);
        let [x1, z1] = column_at(area.max);
        let columns = (x0..=x1).flat_map(|i| (z0..=z1).map(move |k| [i, k]));
        for id in roster.nearby(columns) {
            let feet = roster.patrol(id).expect("indexed patrol").facts().position;
            if area.overlaps(&actor_bounds(feet)) {
                residents.push(feet);
            }
        }
    }

    step_player_with_frontier(
        body,
        input,
        flying,
        map,
        actors,
        mobility,
        FrontierObstacles {
            vehicles: &vehicles,
            residents: &residents,
        },
    );
}
