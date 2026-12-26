//! Fatal drivers are still registered, but cannot pass an alive-only dismount.
//! Keep the body at its true death coordinate. Only the public bag uses a door.
use super::*;
use crate::frontier_data::Restored;
use exa_model::vehicle::VehicleSlot;
use exa_simulation::vehicle::Blocked;

#[cfg(test)]
mod tests;
#[cfg(test)]
mod transaction;

pub(super) struct Parking {
    driver: u32,
    vehicle: fleet::VehicleId,
    revision: u64,
    actors: Vec<[f32; 3]>,
    position: [f32; 3],
}

// Both paths return the counter to publish only if the verified settlement drops items.
pub(super) fn prepare(w: &VoxelWorld, id: u32, p: &Player) -> Result<(Option<Parking>, u64)> {
    let fleet = &w.frontier.fleet;
    let Some(car) = fleet.driven_by(id) else {
        if p.character.inventory.is_empty() {
            return Ok((None, w.survival.last_id));
        }
        let next = w.survival.next_remains_id()?;
        SurvivalArchive::validate_remains_counter(next)?;
        return Ok((None, next));
    };
    anyhow::ensure!(
        w.mode == GameMode::Survival
            && (1..(1 << 31)).contains(&id)
            && car.driver == Some(id)
            && fleet.get(car.id).is_some_and(|row| std::ptr::eq(row, car))
            && (1..fleet::MAX_REVISION).contains(&car.revision),
        "invalid fatal driver binding or revision"
    );
    let uuid = p.profile.uuid.context("anonymous fatal driver")?;
    // A closed sender does not release the registered body. The offline
    // generation can predate succession. retire checks the live roster.
    anyhow::ensure!(
        uuid != [0; 16]
            && w.players
                .iter()
                .all(|(&other, q)| other == id || q.profile.uuid != Some(uuid))
            && w.saved_players
                .get(&uuid)
                .is_none_or(|old| old.uuid == uuid)
            && fleet.tool_owner(&uuid).is_none()
            && p.life_phase() == LifePhase::Fatal
            && !matches!(p.character.death_cause, None | Some(DeathCause::Unknown)),
        "invalid fatal driver profile or cause"
    );
    let pose = car.state.pose;
    // Broken axles at rest still permit leaving the seat.
    anyhow::ensure!(
        car.assembly
            .durability(VehicleSlot::Seat)
            .is_some_and(|hp| hp > 0)
            && (car.state.speed_mm_s() == 0 || car.assembly.check_pedal().is_ok())
            && p.character.body.position == pose.driver_feet(),
        "invalid fatal driver seat or assembly"
    );
    let local = w
        .vehicle_neighbors(pose.position(), id, Some(car.id))
        .map_err(anyhow::Error::msg)?;
    let position = match local.view(&w.terrain).exit(pose) {
        Ok(feet) => feet,
        // exit has already validated the occupied pose. No live actor
        // needs a spawn. Retain ownership here until the vehicle moves.
        Err(Blocked::NoExit) => p.character.body.position,
        Err(reason) => anyhow::bail!("invalid fatal driver pose: {reason:?}"),
    };
    let remains_counter = validate_settlement(w, p, uuid, position)?;
    let parking = Parking {
        driver: id,
        vehicle: car.id,
        revision: car.revision,
        actors: local.actors,
        position,
    };
    Ok((Some(parking), remains_counter))
}

// Audit only this profile and at most one inventory. Reuse the archive's
// cause/body, instance, stack and strictly-less-than-i64::MAX counter checks.
// The real inventory moves once, through ownership::end_life in the caller.
fn validate_settlement(
    w: &VoxelWorld,
    p: &Player,
    uuid: [u8; 16],
    position: [f32; 3],
) -> Result<u64> {
    let mut data = p.saved_data(uuid)?;
    data.inventory.clear();
    let mut archive = SurvivalArchive {
        last_id: w.survival.last_id,
        ..Default::default()
    };
    archive.record(uuid, p);
    archive.lives.insert(
        uuid,
        CharacterLife {
            died_at: Some(w.clock),
            ..p.character.life
        },
    );
    if !p.character.inventory.is_empty() {
        let column = column_at(position);
        anyhow::ensure!(w.terrain.has_column(column), "unexplored driver remains");
        archive.last_id = w.survival.next_remains_id()?;
        for tool in p
            .character
            .inventory
            .iter()
            .filter_map(|item| item.instance)
        {
            anyhow::ensure!(
                w.frontier.fleet.tool_owner(&tool.uuid).is_none(),
                "driver tool already in cargo"
            );
        }
        archive.columns.insert(
            column,
            vec![Bag {
                id: archive.last_id,
                position,
                stacks: p.character.inventory.iter().cloned().collect(),
            }],
        );
    }
    archive.validate(
        std::iter::once(&data),
        w.clock,
        &mut InstanceCheck::default(),
    )?;
    Ok(archive.last_id)
}

pub(super) fn retire(
    frontier: &mut Restored,
    map: &Grid,
    clock: WorldClock,
    p: &Player,
    parking: Option<Parking>,
) -> Result<Option<[f32; 3]>> {
    let Some(uuid) = p.profile.uuid else {
        return Ok(None);
    };
    let roster = frontier.roster.as_mut();
    let retire = || frontier::retire(roster, clock, uuid, p.character.life);
    if let Some(plan) = parking {
        frontier.fleet.leave_on_death(
            plan.vehicle,
            plan.revision,
            plan.driver,
            map,
            &plan.actors,
            retire,
        )?;
        Ok(Some(plan.position))
    } else {
        retire()?;
        Ok(None)
    }
}
