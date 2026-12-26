//! Authoritative survivor facts, independent of zombie AI and v2 checkpoints.
//! The world owns survival lives, simulation scheduling and external reservations.
//! Drive advance on each calendar tick, even with no nearby residents.
use super::{
    actor_bounds,
    patrol::{Behavior, Local, Patrol},
    FirstExploration, Identity,
};
use crate::entity_data::MAX_ENTITIES;
use exa_model::{
    community::{Faction, Reputation, Stock},
    population::ResidentId,
    relief::{self, Character, Relief, Standing},
};
use exa_protocol::{
    community::Resident as PublicResident, CharacterLife, WorldClock, CHUNK_EDGE, WORLD_LIMIT,
};
use exa_simulation::equipment::CollisionBox;
use std::collections::{BTreeMap, BTreeSet, HashMap};

mod ledger;
mod notice;
mod snapshot;
#[cfg(test)]
mod tests;
mod tracking;

pub use ledger::{Action, Panel, Prepared};
pub use snapshot::{ResidentRecord, ScoreRecord, Snapshot};
pub use tracking::{TrackingPage, TRACKING_PAGE_SIZE};

type Uuid = [u8; 16];
// Same bound as PlayerArchive, independent of the shared NPC budget.
const MAX_PROFILES: usize = 10_000;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Error {
    Capacity,
    Conflict,
    InvalidPatrol,
    InvalidLife,
    InvalidScores,
    InvalidRevision,
    InvalidStock,
    InvalidClock,
    WrongSeed,
    Stale,
    Relief(relief::Error),
}

impl From<relief::Error> for Error {
    fn from(value: relief::Error) -> Self {
        Self::Relief(value)
    }
}

/// Live or staged non-resident entities. Include other reservations from
/// this batch. Check either key (including offline UUIDs and item instances)
/// and every solid body, including passengers. Unknown occupancy must veto.
#[derive(Clone, Copy)]
pub struct External<'a> {
    pub other_entities: usize,
    pub taken: &'a dyn Fn(u32, Uuid) -> bool,
    pub occupied: &'a dyn Fn(CollisionBox) -> bool,
}

impl External<'_> {
    fn budget(self, residents: usize) -> Result<(), Error> {
        if self.other_entities > MAX_ENTITIES || residents > MAX_ENTITIES - self.other_entities {
            return Err(Error::Capacity);
        }
        Ok(())
    }
}

#[derive(Clone, Copy)]
struct Resident {
    patrol: Patrol,
    ledger: Relief,
    revision: u64,
    last_step: Option<u64>,
    greeting: bool,
}

impl Resident {
    fn greeting(&self, tick: u64) -> bool {
        self.last_step == Some(tick) && self.greeting
    }

    fn public(&self, tick: u64) -> PublicResident {
        let facts = self.patrol.facts();
        PublicResident {
            id: facts.identity.network_id,
            faction: facts.identity.faction as u8,
            position: facts.position,
            yaw: facts.yaw,
            greeting: self.greeting(tick),
        }
    }
}

#[derive(Clone, Copy)]
struct Profile {
    standing: Standing,
    // Derived from the current survival life. Never saved independently.
    dead: bool,
}

pub struct Roster {
    seed: u64,
    now: u64,
    world: hecs::World,
    ids: BTreeMap<u32, hecs::Entity>,
    uuids: BTreeSet<Uuid>,
    profiles: BTreeMap<Uuid, Profile>,
    deadlines: BTreeSet<(u64, u32)>,
    claims: HashMap<Character, BTreeSet<u32>>,
}

impl Roster {
    /// Even a retired viewer with no visible residents needs a settled roster
    /// from this world. Neither notices nor tracking run for that viewer.
    pub(in crate::voxel) fn check_frame_origin(
        &self,
        world_seed: u64,
        clock: WorldClock,
    ) -> Result<(), Error> {
        if self.seed != world_seed {
            return Err(Error::WrongSeed);
        }
        if self.now != clock.elapsed_ticks() {
            return Err(Error::InvalidClock);
        }
        Ok(())
    }

    pub fn len(&self) -> usize {
        self.ids.len()
    }

    pub fn is_empty(&self) -> bool {
        self.ids.is_empty()
    }

    pub fn taken(&self, id: u32, uuid: Uuid) -> bool {
        self.ids.contains_key(&id)
            || self.uuids.contains(&uuid)
            || self.profiles.contains_key(&uuid)
    }

    // Both tracking pages and public notices are read at the settled clock.
    // A read must never advance the roster or settle expired claims.
    fn check_projection_clock(&self, clock: WorldClock) -> Result<(), Error> {
        if clock.elapsed_ticks() != self.now || self.now > i64::MAX as u64 {
            return Err(Error::InvalidClock);
        }
        Ok(())
    }

    // A broken secondary index must reject the entire projection, including
    // the one-row lookahead of a private page. Never panic on a stale handle.
    fn checked_resident(&self, id: u32) -> Result<Resident, Error> {
        let handle = *self.ids.get(&id).ok_or(Error::Stale)?;
        let entry = *self
            .world
            .get::<&Resident>(handle)
            .map_err(|_| Error::Stale)?;
        let facts = entry.patrol.facts();
        if facts.identity.network_id != id
            || !self.uuids.contains(&facts.identity.uuid)
            || !Patrol::valid_structure(self.seed, facts)
        {
            return Err(Error::InvalidPatrol);
        }
        Ok(entry)
    }

    fn read(&self, id: u32) -> Option<Resident> {
        let handle = *self.ids.get(&id)?;
        Some(
            *self
                .world
                .get::<&Resident>(handle)
                .expect("indexed resident"),
        )
    }

    fn write(&mut self, id: u32) -> &mut Resident {
        self.world
            .query_one_mut::<&mut Resident>(self.ids[&id])
            .expect("indexed resident")
    }

    fn insert(&mut self, patrol: Patrol, ledger: Relief, revision: u64) {
        let identity = patrol.facts().identity;
        let id = identity.network_id;
        let handle = self.world.spawn((Resident {
            patrol,
            ledger,
            revision,
            last_step: None,
            greeting: false,
        },));
        self.ids.insert(id, handle);
        self.uuids.insert(identity.uuid);
        self.index(id, ledger);
    }

    /// Call before publishing the column. Recompute from the actual plan to
    /// reject a stale site even when it still has structurally valid geometry.
    pub fn create(
        &mut self,
        plan: &FirstExploration<'_>,
        target: Identity,
        clock: WorldClock,
        external: External<'_>,
    ) -> Result<(), Error> {
        external.budget(self.len() + 1)?;
        if plan.seed != self.seed {
            return Err(Error::WrongSeed);
        }
        let site = plan
            .candidates()
            .into_iter()
            .find(|s| s.identity() == target)
            .ok_or(Error::Conflict)?;
        let patrol = Patrol::new(&site, plan.staged).ok_or(Error::InvalidPatrol)?;
        if !site.can_commit(
            self.seed,
            plan.known,
            |id, uuid| self.taken(id, uuid) || (external.taken)(id, uuid),
            |area| self.occupied(area) || (external.occupied)(area),
        ) {
            return Err(Error::Conflict);
        }
        self.advance(clock)?;
        let ledger = Relief::new(Stock::new(target.faction), self.now)?;
        self.insert(patrol, ledger, 1);
        Ok(())
    }

    /// Copy for inspection or Patrol::can_interact with fresh local data.
    pub fn patrol(&self, id: u32) -> Option<Patrol> {
        Some(self.read(id)?.patrol)
    }

    /// Home never changes. B3a's two canonical keys per column are the
    /// spatial index; sleep does not remove either key. Sort across columns.
    pub fn nearby(&self, columns: impl IntoIterator<Item = [i32; 2]>) -> Vec<u32> {
        if self.ids.is_empty() {
            return Vec::new();
        }
        let mut ids = BTreeSet::new();
        for home in columns {
            for faction in Faction::ALL {
                if let Some(key) = ResidentId::for_home(home, faction) {
                    if self.ids.contains_key(&key.get()) {
                        ids.insert(key.get());
                    }
                }
            }
        }
        ids.into_iter().collect()
    }

    /// B3b keeps the entire body inside home. Range queries use the X-major,
    /// then Z order of B3a network IDs. Invalid queries fail closed.
    pub fn occupied(&self, area: CollisionBox) -> bool {
        if (0..3).any(|i| {
            !area.min[i].is_finite() || !area.max[i].is_finite() || area.min[i] >= area.max[i]
        }) {
            return true;
        }
        const HALF: i32 = WORLD_LIMIT / CHUNK_EDGE;
        let column = |v: f32| ((v / CHUNK_EDGE as f32).floor() as i32).clamp(-HALF, HALF - 1);
        let intersects = |&handle: &hecs::Entity| {
            let resident = self
                .world
                .get::<&Resident>(handle)
                .expect("indexed resident");
            area.overlaps(&actor_bounds(resident.patrol.facts().position))
        };
        let first = column(area.min[0]);
        let last = column(area.max[0]);
        // One ordered range per faction and X. A sparse settlement can have
        // fewer residents than the number of ranges needed for a wide box.
        if (last - first + 1) as usize * Faction::ALL.len() > self.ids.len() {
            return self.ids.values().any(intersects);
        }
        let lo = column(area.min[2]);
        let hi = column(area.max[2]);
        for x in first..=last {
            for faction in Faction::ALL {
                let key = |z| {
                    ResidentId::for_home([x, z], faction)
                        .expect("clamped column")
                        .get()
                };
                if self
                    .ids
                    .range(key(lo)..=key(hi))
                    .any(|(_, handle)| intersects(handle))
                {
                    return true;
                }
            }
        }
        false
    }

    /// Presentation only. Pass the current simulation tick, never the relief clock.
    pub fn greeting(&self, id: u32, tick: u64) -> bool {
        self.read(id).is_some_and(|entry| entry.greeting(tick))
    }

    pub(in crate::voxel) fn public_resident(&self, id: u32, tick: u64) -> Option<PublicResident> {
        let handle = *self.ids.get(&id)?;
        Some(self.world.get::<&Resident>(handle).ok()?.public(tick))
    }

    /// Visit active IDs once in order, rebuilding complete Local between
    /// calls. The simulation tick here is unrelated to the relief clock.
    pub fn step(&mut self, id: u32, tick: u64, local: &Local<'_>) -> Result<Behavior, Error> {
        let resident = self.read(id).ok_or(Error::Stale)?;
        if resident.last_step.is_some_and(|last| tick <= last) {
            return Err(Error::Stale);
        }
        let mut patrol = resident.patrol;
        let behavior = patrol.step(tick, local);
        let facts = patrol.facts();
        let area = actor_bounds(facts.position);
        if Faction::ALL
            .into_iter()
            .filter(|&f| f != facts.identity.faction)
            .filter_map(|f| ResidentId::for_home(facts.identity.home, f))
            .filter_map(|key| self.patrol(key.get()))
            .any(|other| area.overlaps(&actor_bounds(other.facts().position)))
        {
            return Err(Error::Conflict);
        }
        let entry = self.write(id);
        entry.patrol = patrol;
        entry.last_step = Some(tick);
        entry.greeting = matches!(behavior, Behavior::Greeting(_));
        Ok(behavior)
    }
}
