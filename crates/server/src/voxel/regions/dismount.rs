//! Checkpoint projection and disconnect share the occupied-pose checks.
//! Only disconnect commits a live seat change.
use super::*;
use exa_model::vehicle::VehicleSlot;
use exa_simulation::vehicle::Blocked;
use fleet::Vehicle;

mod disconnect;
#[cfg(test)]
mod tests;

impl VoxelWorld {
    pub(super) fn checkpoint_players(&self) -> Result<(PlayerArchive, Vec<[f32; 3]>)> {
        let fleet = &self.frontier.fleet;
        let mut drivers = Vec::new();
        // Validate *all* seats before allowing neighbors to omit any driver
        // from the walking set. Fleet::all visits records by stable vehicle ID.
        for car in fleet.all() {
            if let Some(id) = car.driver {
                let uuid = self
                    .checkpoint_driver(id, car)
                    .with_context(|| format!("invalid occupied vehicle {}", car.id.get()))?;
                drivers.push((id, car, uuid));
            }
        }
        let mut walking = Vec::with_capacity(self.players.len());
        for (&id, p) in &self.players {
            if let Some(car) = fleet.driven_by(id) {
                anyhow::ensure!(car.driver == Some(id), "occupied vehicle driver mismatch");
            } else if p.life_phase() == LifePhase::Alive {
                walking.push(p.character.body.position);
            }
        }

        // Capture and validate each original body, including velocity, once.
        // captured_players yields the UUID-ordered union from a BTreeMap.
        let mut archive = self.captured_players()?;
        let first_driver = walking.len();
        for (id, car, uuid) in drivers {
            let feet = self
                .checkpoint_exit(id, car, &walking[first_driver..])
                .with_context(|| format!("cannot dismount occupied vehicle {}", car.id.get()))?;
            let index = archive
                .players
                .binary_search_by_key(&uuid, |p| p.uuid)
                .map_err(|_| anyhow::anyhow!("missing occupied vehicle profile"))?;
            let record = &mut archive.players[index];
            record.pos = feet.map(f64::from);
            record.motion = [0.; 3];
            record.on_ground = true;
            walking.push(feet);
        }
        Ok((archive, walking))
    }

    fn checkpoint_driver(&self, id: u32, car: &Vehicle) -> Result<[u8; 16]> {
        let fleet = &self.frontier.fleet;
        anyhow::ensure!(
            self.mode == GameMode::Survival
                && (1..(1 << 31)).contains(&id)
                && fleet.driven_by(id).is_some_and(|v| std::ptr::eq(v, car))
                && fleet.get(car.id).is_some_and(|v| std::ptr::eq(v, car)),
            "invalid driver binding"
        );
        // Registration, not channel liveness, owns the body until unloading.
        let p = self.players.get(&id).context("unregistered driver")?;
        let uuid = p.profile.uuid.context("anonymous driver")?;
        anyhow::ensure!(
            uuid != [0; 16]
                && self
                    .players
                    .iter()
                    .all(|(&other, q)| other == id || q.profile.uuid != Some(uuid))
                && p.life_phase() == LifePhase::Alive
                && (1..=100).contains(&p.character.hp)
                && p.character.death_cause.is_none(),
            "invalid or duplicate driver profile"
        );
        // An offline record can predate succession. The live life and roster
        // are authoritative, just as in captured_survival.
        self.check_returning_profile(uuid, p.character.life)?;
        // An impact may have disabled an axle. Do not require propulsion.
        anyhow::ensure!(
            car.assembly
                .durability(VehicleSlot::Seat)
                .is_some_and(|hp| hp > 0)
                && p.character.body.position == car.state.pose.driver_feet(),
            "invalid driver seat"
        );
        Ok(uuid)
    }

    /// For a verified live binding. Only previously staged drivers are extra
    /// actors here. Normal Leave must never use the checkpoint spawn fallback.
    fn checkpoint_exit(&self, id: u32, car: &Vehicle, staged: &[[f32; 3]]) -> Result<[f32; 3]> {
        let mut local = self
            .vehicle_neighbors(car.state.pose.position(), id, Some(car.id))
            .map_err(anyhow::Error::msg)?;
        self.dismount_site(id, car, staged, &mut local)?
            .context("no safe exit or spawn position")
    }

    /// None means a valid seat with neither an exit nor a safe spawn.
    /// The search appends temporary reservations to the local actor list.
    fn dismount_site(
        &self,
        id: u32,
        car: &Vehicle,
        staged: &[[f32; 3]],
        local: &mut garage::neighbors::Neighbors,
    ) -> Result<Option<[f32; 3]>> {
        let pose = car.state.pose;
        local.actors.extend_from_slice(staged);
        let available = |feet| {
            valid_position(feet)
                && !exa_simulation::overlaps_grid(feet, &self.terrain)
                && self.actors_clear(feet, id)
                && staged.iter().all(|&other| distance(other, feet) > 1.)
        };
        loop {
            // exit checks the entire occupied pose before trying any corridor.
            // A legal transfer can still be too close for either login order.
            // Reserving that candidate excludes it on the next call (four faces).
            match local.view(&self.terrain).exit(pose) {
                Ok(feet) if available(feet) => return Ok(Some(feet)),
                Ok(feet) => local.actors.push(feet),
                Err(Blocked::NoExit) => break,
                Err(reason) => anyhow::bail!("invalid occupied pose: {reason:?}"),
            }
        }
        let spawn = self
            .spawn_sites
            .iter()
            .filter_map(|p| {
                terrain::standing_position(&self.terrain, p[0].floor() as i32, p[2].floor() as i32)
            })
            .filter(|&feet| available(feet))
            .find(|&feet| {
                // Spawn bypasses the transfer corridor. A jumping actor can
                // clear the one-metre login distance yet overlap the body.
                // Query at the spawn itself, including sleeping zombies.
                let area = survivors::actor_bounds(feet);
                self.players
                    .values()
                    .filter(|p| p.character.hp > 0)
                    .map(|p| p.character.body.position)
                    .chain(staged.iter().copied())
                    .chain(
                        self.npcs
                            .nearby(feet, 2. * exa_simulation::RADIUS)
                            .map(|(_, n)| n.body.position),
                    )
                    .all(|other| !area.overlaps(&survivors::actor_bounds(other)))
            });
        Ok(spawn)
    }
}
