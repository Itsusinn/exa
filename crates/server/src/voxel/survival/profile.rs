//! Join the per-UUID maps once for both archive checks and reconnects.
//! An unregistered UUID has no rows. A partial profile must never receive a new life.
use super::*;

pub(in crate::voxel) struct ArchivedProfile<'a> {
    pub(in crate::voxel) life: CharacterLife,
    needs: &'a needs::SavedNeeds,
    recovery: &'a recovery::Recovery,
    thermal: &'a thermal::Thermal,
    injuries: &'a injury::Injuries,
    progression: &'a Progression,
    death_cause: Option<DeathCause>,
}

impl SurvivalArchive {
    pub(in crate::voxel) fn record(&mut self, uuid: [u8; 16], p: &Player) {
        self.lives.insert(uuid, p.character.life);
        self.progression
            .insert(uuid, p.character.progression.clone());
        if let Some(cause) = p.character.death_cause {
            self.deaths
                .insert(uuid, (p.character.life.generation, cause));
        } else {
            self.deaths.remove(&uuid);
        }
        self.injuries.insert(uuid, p.character.injuries);
        self.thermal.insert(uuid, p.character.thermal);
        self.bodies.insert(
            uuid,
            needs::SavedNeeds::capture(p.character.needs, p.profile.cooldowns),
        );
        self.recovery.insert(uuid, p.character.recovery);
    }

    pub(in crate::voxel) fn profile(&self, uuid: &[u8; 16]) -> Result<Option<ArchivedProfile<'_>>> {
        let Some(&life) = self.lives.get(uuid) else {
            anyhow::ensure!(
                !self.bodies.contains_key(uuid)
                    && !self.recovery.contains_key(uuid)
                    && !self.thermal.contains_key(uuid)
                    && !self.injuries.contains_key(uuid)
                    && !self.progression.contains_key(uuid)
                    && !self.deaths.contains_key(uuid),
                "orphan survival records"
            );
            return Ok(None);
        };
        let progression = self
            .progression
            .get(uuid)
            .filter(|p| p.generation() == life.generation)
            .context("missing or mismatched character progression")?;
        let death = self.deaths.get(uuid);
        anyhow::ensure!(
            death.map(|d| d.0) == life.died_at.map(|_| life.generation),
            "death record mismatch"
        );
        Ok(Some(ArchivedProfile {
            life,
            needs: self.bodies.get(uuid).context("missing needs record")?,
            recovery: self.recovery.get(uuid).context("missing recovery record")?,
            thermal: self.thermal.get(uuid).context("missing thermal record")?,
            injuries: self.injuries.get(uuid).context("missing injury record")?,
            progression,
            death_cause: death.map(|d| d.1),
        }))
    }
}

impl ArchivedProfile<'_> {
    pub(in crate::voxel) fn restore(self, character: &mut player::Character) -> needs::Cooldowns {
        let (needs, cooldowns) = self.needs.restore();
        character.needs = needs;
        character.recovery = *self.recovery;
        character.thermal = *self.thermal;
        character.injuries = *self.injuries;
        character.progression = self.progression.clone();
        character.death_cause = self.death_cause;
        cooldowns
    }

    pub(super) fn validate(&self, player: &PlayerData, clock: WorldClock) -> Result<()> {
        let life = self.life;
        anyhow::ensure!(
            self.needs.valid(life, clock)
                && self.injuries.valid(life)
                && self.thermal.valid(life)
                && self.recovery.valid(life)
                && life.generation > 0
                && life.died_at.is_none_or(|at| at <= clock)
                && (player.health == 0.0) == life.died_at.is_some()
                && (life.died_at.is_none()
                    || (player.inventory.is_empty()
                        && valid_position(player.pos.map(|x| x as f32)))),
            "invalid character life or dead inventory"
        );
        if let Some(cause) = self.death_cause {
            let consistent = match cause {
                DeathCause::Unknown | DeathCause::OutOfWorld => true,
                DeathCause::Combat | DeathCause::BloodLoss => self.injuries.bleeding(),
                DeathCause::Hypothermia => self.thermal.cold() == Cold::Severe,
                DeathCause::Starvation | DeathCause::Dehydration => {
                    self.needs.restore().0.matches_death(cause)
                }
            };
            anyhow::ensure!(consistent, "death cause conflicts with final body state");
        }
        Ok(())
    }
}

#[test]
fn reconnect_rejects_partial_and_cross_life_records_before_publishing_the_player() {
    let (mut world, _rx) = tests::fixture();
    let uuid = [1; 16];
    let inventory = world.players[&1].character.inventory.clone();
    world.unregister_player(1);
    let original = world.survival.clone();
    let (tx, _rx) = mpsc::channel(16);
    for variant in 0..4 {
        world.survival = original.clone();
        match variant {
            0 => {
                world.survival.injuries.remove(&uuid);
            }
            1 => {
                world.survival.deaths.insert(uuid, (1, DeathCause::Unknown));
            }
            2 => {
                world
                    .survival
                    .progression
                    .insert(uuid, Progression::new(2).unwrap());
            }
            3 => {
                world.survival.lives.remove(&uuid);
            }
            _ => unreachable!(),
        }
        let before = rmp_serde::to_vec(&world.survival).unwrap();
        assert!(world
            .register_profile(3, uuid, "Alice".into(), tx.clone())
            .is_err());
        assert!(!world.players.contains_key(&3));
        assert_eq!(rmp_serde::to_vec(&world.survival).unwrap(), before);
    }
    world.survival = original;
    world.register_profile(3, uuid, "Alice".into(), tx).unwrap();
    assert_eq!(world.players[&3].character.inventory, inventory);
}
