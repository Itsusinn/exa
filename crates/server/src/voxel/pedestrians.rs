//! One authoritative pedestrian step. The caller supplies ordinary actors
//! (no seated players) from the live NPC index and the tick's walking players.
//! Query the other two indices here, immediately before each individual sweep.
use super::{survivors::actor_bounds, Body, Grid, PlayerInput};
use crate::frontier_data::Restored;
use exa_protocol::column_at;
use exa_simulation::{
    step_player_with_frontier,
    vehicle::pedestrian::{sweep_bounds, FrontierObstacles, VehicleObstacles},
    Mobility,
};

#[cfg(test)]
mod tests;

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
