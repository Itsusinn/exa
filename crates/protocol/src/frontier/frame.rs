//! Recipient-specific companion to the same authoritative Snapshot3d.
//!
//! On send, settle the world and check access before projecting both parts.
//! On receipt, establish the connection and frame order first. On either
//! path call validate_for before publishing or adopting anything. Reject both
//! parts on failure. Keep cross-frame life, input, crafting and disconnect
//! checks in the session. The world owns completeness, geometry and seat pose.

use super::{
    notices::{self, Notices},
    private::{self, PrivateSnapshot, Selection},
    PublicScene,
};
use crate::{GameMode, ItemRegistry, NearColumns, Snapshot3d, WorldClock};
use serde::{de::Error as _, ser::Error as _, Deserialize, Deserializer, Serialize, Serializer};

#[cfg(test)]
mod tests;

#[derive(Clone, Debug, PartialEq)]
pub struct FrontierSnapshot {
    /// Simulation step, independent of the calendar and executed input seq.
    pub tick: u64,
    /// Older saves can have a calendar offset. Never substitute ClockSync.
    pub clock: WorldClock,
    pub scene: PublicScene,
    pub notices: Notices,
    pub private: Option<Box<PrivateSnapshot>>,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Error {
    Tick,
    Clock,
    PlayerId,
    Mode,
    Generation,
    Health,
    DeathTime,
    DeathCause,
    MissingPrivate,
    UnexpectedPrivate,
    SandboxResidents,
    SandboxDriver,
    MissingActor,
    UnexpectedActor,
    DuplicateActor,
    ActorMismatch,
    Scene(super::Error),
    Private(private::Error),
    Notices(notices::Error),
}

impl FrontierSnapshot {
    fn check_time(&self) -> Result<(), Error> {
        if self.tick > i64::MAX as u64 {
            return Err(Error::Tick);
        }
        if self.clock.elapsed_ticks() > i64::MAX as u64 {
            return Err(Error::Clock);
        }
        Ok(())
    }

    /// For registered profiles. Use mode, player ID and catalog from the world
    /// or established connection, not from the private payload. The owner in
    /// this same world snapshot supplies the life and authoritative feet.
    pub fn validate_for(
        &self,
        mode: GameMode,
        player_id: u32,
        snapshot: &Snapshot3d,
        items: &ItemRegistry,
    ) -> Result<(), Error> {
        self.validate_view(mode, player_id, snapshot, items)
            .map(|_| ())
    }

    /// Perform the complete frame check and return the exact public coverage
    /// for preparing the same snapshot's collision and seat geometry.
    pub fn validate_view(
        &self,
        mode: GameMode,
        player_id: u32,
        snapshot: &Snapshot3d,
        items: &ItemRegistry,
    ) -> Result<NearColumns, Error> {
        self.check_time()?;
        if !(1..=i32::MAX as u32).contains(&player_id) {
            return Err(Error::PlayerId);
        }
        if !(0..=100).contains(&snapshot.hp) {
            return Err(Error::Health);
        }
        let generation = match (mode, snapshot.survival.as_deref()) {
            (GameMode::Sandbox, None) => {
                if !self.scene.residents().is_empty() || !self.notices.rows().is_empty() {
                    return Err(Error::SandboxResidents);
                }
                if self.scene.vehicles().iter().any(|v| v.driver.is_some()) {
                    return Err(Error::SandboxDriver);
                }
                None
            }
            (GameMode::Survival, Some(owner)) => {
                let life = owner.life;
                if life.generation == 0 {
                    return Err(Error::Generation);
                }
                if life.died_at.is_some() != (snapshot.hp == 0) {
                    return Err(Error::Health);
                }
                if life.died_at.is_some_and(|at| at > self.clock) {
                    return Err(Error::DeathTime);
                }
                // Pre-v24 deaths migrate to Some(Unknown).
                if owner.death_cause.is_some() != life.died_at.is_some() {
                    return Err(Error::DeathCause);
                }
                life.died_at.is_none().then_some(life.generation)
            }
            _ => return Err(Error::Mode),
        };

        // Sandbox keeps its actor even at zero HP until respawn.
        let expected = mode == GameMode::Sandbox || generation.is_some();
        check_actor(snapshot, player_id, expected)?;
        let near = self
            .scene
            .validate_view(snapshot.body.position, &snapshot.actors)
            .map_err(Error::Scene)?;
        let now = self.clock.elapsed_ticks();
        let private = self.private.as_deref();
        match (generation, private) {
            (Some(life), Some(view)) => view
                .validate_for(player_id, life, now, &self.scene, items)
                .map_err(Error::Private)?,
            (Some(_), None) => return Err(Error::MissingPrivate),
            (None, Some(_)) => return Err(Error::UnexpectedPrivate),
            (None, None) => {}
        }
        // validate_for above already checked the private page and panel.
        self.notices
            .check_header(&self.scene, now, private)
            .map_err(Error::Notices)?;
        self.notices
            .merge(&self.scene, near, now, private)
            .map_err(Error::Notices)?;
        Ok(near)
    }

    // The nested codecs already check limits, ordering, individual rows and
    // the private envelope. Bind their keys and timestamps without inventing
    // a viewer. Missing tracking targets may be distant. Actor matching and
    // catalog checks still need validate_for.
    fn check_wire(&self) -> Result<(), Error> {
        self.check_time()?;
        let now = self.clock.elapsed_ticks();
        let residents = self.scene.residents();
        let rows = self.notices.rows();
        if residents.iter().map(|r| r.id).ne(rows.iter().map(|n| n.id)) {
            return Err(Error::Notices(notices::Error::ResidentMismatch));
        }
        // Notices requires all rows to have the same tick.
        if rows.first().is_some_and(|row| row.tick != now) {
            return Err(Error::Notices(notices::Error::Clock));
        }
        let Some(view) = self.private.as_deref() else {
            return Ok(());
        };
        if view.elapsed_ticks != now {
            return Err(Error::Private(private::Error::Clock));
        }
        let panel = match view
            .check_driver_selection(&self.scene)
            .map_err(Error::Private)?
        {
            Some(Selection::Resident(panel)) => {
                if self.scene.resident(panel.key.id).is_none() {
                    return Err(Error::Private(private::Error::ResidentMismatch));
                }
                Some(panel)
            }
            Some(Selection::Vehicle(cargo)) => {
                let vehicle = self
                    .scene
                    .vehicle(cargo.target.id)
                    .filter(|v| v.target == cargo.target && v.driver.is_none())
                    .and_then(|v| v.validated_assembly())
                    .ok_or(Error::Private(private::Error::Cargo))?;
                if cargo.slots.is_some() != (vehicle.cargo_slots() != 0) {
                    return Err(Error::Private(private::Error::Cargo));
                }
                None
            }
            None => None,
        };
        let page = &view.tracking.rows;
        for (notice, resident) in rows.iter().zip(residents) {
            let selected = panel.filter(|p| p.key.id == resident.id);
            let hint = page
                .binary_search_by_key(&resident.id, |r| r.id)
                .ok()
                .map(|i| &page[i]);
            if selected.is_some() || hint.is_some() {
                notice
                    .validate_for(resident, now, selected, hint)
                    .map_err(|e| Error::Notices(notices::Error::Notice(e)))?;
            }
        }
        Ok(())
    }
}

fn check_actor(snapshot: &Snapshot3d, id: u32, expected: bool) -> Result<(), Error> {
    let mut actors = snapshot.actors.iter().filter(|a| a.id == id);
    let Some(actor) = actors.next() else {
        return if expected {
            Err(Error::MissingActor)
        } else {
            Ok(())
        };
    };
    if !expected {
        return Err(Error::UnexpectedActor);
    }
    if actors.next().is_some() {
        return Err(Error::DuplicateActor);
    }
    if actor.kind != 0
        || actor.position != snapshot.body.position
        || actor.hp != snapshot.hp
        || actor.max_hp != 100
    {
        return Err(Error::ActorMismatch);
    }
    Ok(())
}

impl Serialize for FrontierSnapshot {
    fn serialize<S: Serializer>(&self, serializer: S) -> Result<S::Ok, S::Error> {
        self.check_wire()
            .map_err(|e| S::Error::custom(format_args!("invalid frontier frame: {e:?}")))?;
        (
            self.tick,
            self.clock,
            &self.scene,
            &self.notices,
            &self.private,
        )
            .serialize(serializer)
    }
}

impl<'de> Deserialize<'de> for FrontierSnapshot {
    fn deserialize<D: Deserializer<'de>>(deserializer: D) -> Result<Self, D::Error> {
        let (tick, clock, scene, notices, private) = Deserialize::deserialize(deserializer)?;
        let frame = Self {
            tick,
            clock,
            scene,
            notices,
            private,
        };
        frame
            .check_wire()
            .map_err(|e| D::Error::custom(format_args!("invalid frontier frame: {e:?}")))?;
        Ok(frame)
    }
}
