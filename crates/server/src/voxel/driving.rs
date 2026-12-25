//! Advance an existing seat in the sorted player loop. No boarding or session
//! changes here. Keep the input queued until every fallible check has passed.
use super::{fleet, Body, GameMode, LifePhase, PlayerInput, VoxelWorld};
use crate::frontier_data::Transfer;
use anyhow::{ensure, Context, Result};
use exa_model::vehicle::VehicleSlot;
use exa_simulation::vehicle::drive::{self, Stop};

#[cfg(test)]
mod tests;

impl VoxelWorld {
    pub(super) fn tick_driver(&mut self, id: u32, idle: PlayerInput) {
        if let Err(error) = self.drive_player(id, idle) {
            tracing::error!(player_id = id, tick = self.tick, %error, "driver step rejected");
            // Even a rejected transaction cannot pause a living player's clock.
            if self.mode == GameMode::Survival {
                let p = self.players.get_mut(&id).expect("registered driver");
                p.tick_vitals(&self.terrain, self.clock, idle, false, false);
            }
        }
    }

    fn drive_player(&mut self, id: u32, idle: PlayerInput) -> Result<()> {
        let fleet = &self.frontier.fleet;
        let car = fleet.driven_by(id).context("missing driver binding")?;
        let p = &self.players[&id];
        let uuid = p.profile.uuid.context("anonymous driver")?;
        ensure!(
            self.mode == GameMode::Survival
                && car.driver == Some(id)
                && fleet.get(car.id).is_some_and(|v| std::ptr::eq(v, car))
                && uuid != [0; 16]
                && self
                    .players
                    .iter()
                    .all(|(&other, q)| other == id || q.profile.uuid != Some(uuid))
                && p.life_phase() == LifePhase::Alive
                && (1..=100).contains(&p.character.hp)
                && p.character.death_cause.is_none(),
            "invalid driver binding or profile"
        );
        self.check_returning_profile(uuid, p.character.life)?;
        ensure!(
            p.character.body.position == car.state.pose.driver_feet()
                && car
                    .assembly
                    .durability(VehicleSlot::Seat)
                    .is_some_and(|hp| hp > 0),
            "invalid driver seat"
        );

        // No world or FIFO change between this peek and execute. Fetch fresh
        // neighbors here so lower player IDs have already moved this tick.
        let input = p
            .connection
            .inputs
            .inbox
            .front()
            .map_or(idle, |&(_, input)| input);
        let local = self
            .vehicle_neighbors(car.state.pose.position(), id, Some(car.id))
            .map_err(anyhow::Error::msg)?;
        let step = drive::step(&local.view(&self.terrain), car.state, car.assembly, input)
            .map_err(|e| anyhow::anyhow!("invalid drive step: {e:?}"))?;
        if let Some(Stop::InvalidStart(reason)) = step.stop {
            anyhow::bail!("invalid occupied footprint: {reason:?}");
        }

        let p = self.players.get_mut(&id).context("missing driver")?;
        let mut state = car.state;
        if car.revision == fleet::MAX_REVISION - 1 {
            // Fleet forced the last drive to park. Look and acknowledge
            // controls normally, but never spend the revision reserved for Leave.
            ensure!(state.speed_mm_s() == 0, "moving at final seat revision");
        } else if step.state != state || step.assembly != car.assembly {
            let before = car.assembly.fuel_millijoules();
            let after = step.assembly.fuel_millijoules();
            let debit = if step.spent_millijoules == 0 {
                ensure!(before == after, "unexpected vehicle fuel change");
                None
            } else {
                Some(self.frontier.energy.preview(
                    Transfer::Drive(step.spent_millijoules),
                    before,
                    after,
                )?)
            };
            let (vehicle, revision) = (car.id, car.revision);
            let receipt = self
                .frontier
                .fleet
                .replace(
                    vehicle,
                    revision,
                    fleet::Change::Drive { driver: id, step },
                    &self.terrain,
                    &local.actors,
                )
                .map_err(|e| anyhow::anyhow!("drive commit rejected: {e:?}"))?;

            // No fallible work after replace. Its receipt may override speed.
            state = receipt.state;
            if let Some(energy) = debit {
                self.frontier.energy = energy;
            }
            // Motion and assist fuel share the normal world checkpoint.
            // Only committed impact damage adds an immediate save request.
            self.survival_dirty |= step.impact.is_some_and(|hit| hit.damage > 0);
        }
        let feet = state.pose.driver_feet();
        let moved = exa_simulation::distance(p.character.body.position, feet) > 0.001;
        p.connection.inputs.execute(idle, |input| {
            p.character.yaw = input.yaw;
            p.character.pitch = input.pitch;
            p.actions.flying = false;
            p.character.body = Body {
                position: feet,
                velocity: state
                    .pose
                    .forward()
                    .map(|v| v * state.speed_mm_s() as f32 / 1000.),
                grounded: false,
            };
        });
        // Only displacement counts. Space brakes and no walking action fires.
        p.tick_vitals(&self.terrain, self.clock, idle, moved, false);
        Ok(())
    }
}
