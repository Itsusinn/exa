use super::super::patrol::Facts;
use super::ledger::changed;
use super::*;
use exa_model::{
    community::StockFields,
    relief::{Fields, Phase},
};
use exa_simulation::grid::Grid;

/// Typed in-memory adapter. The wire reader must check widths, tags and
/// required fields before constructing Identity, Phase and Character.
/// Keep vectors until duplicate keys have been checked.
#[derive(Clone, Debug, PartialEq)]
pub struct Snapshot {
    pub seed: u64,
    pub as_of: u64,
    pub residents: Vec<ResidentRecord>,
    pub scores: Vec<ScoreRecord>,
}

#[derive(Clone, Copy, Debug, PartialEq)]
pub struct ResidentRecord {
    pub patrol: Facts,
    pub revision: u64,
    pub faction_id: u8,
    pub stock: StockFields,
    pub created_at: u64,
    pub tick: u64,
    pub serial: u64,
    pub phase: Phase,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct ScoreRecord {
    pub uuid: Uuid,
    pub generation: u32,
    pub valley_aid: i8,
    pub road_crew: i8,
}

impl From<Resident> for ResidentRecord {
    fn from(entry: Resident) -> Self {
        let fields = entry.ledger.fields();
        Self {
            patrol: entry.patrol.facts(),
            revision: entry.revision,
            faction_id: fields.stock.faction() as u8,
            stock: fields.stock.fields(),
            created_at: fields.created_at,
            tick: fields.tick,
            serial: fields.serial,
            phase: fields.phase,
        }
    }
}

fn character(uuid: Uuid, life: CharacterLife, clock: WorldClock) -> Result<Character, Error> {
    if life.died_at.is_some_and(|at| at > clock) {
        return Err(Error::InvalidLife);
    }
    Character::new(uuid, life.generation).ok_or(Error::InvalidLife)
}

impl Roster {
    /// New survival world (empty map) or v28 migration only. The caller
    /// supplies the complete, already duplicate-checked survival lives.
    pub fn from_v28(
        seed: u64,
        clock: WorldClock,
        lives: &BTreeMap<Uuid, CharacterLife>,
    ) -> Result<Self, Error> {
        if lives.len() > MAX_PROFILES {
            return Err(Error::Capacity);
        }
        let mut roster = Self {
            seed,
            now: 0,
            world: hecs::World::new(),
            ids: BTreeMap::new(),
            uuids: BTreeSet::new(),
            profiles: BTreeMap::new(),
            deadlines: BTreeSet::new(),
            claims: HashMap::new(),
        };
        roster.advance(clock)?;
        for (&uuid, &life) in lives {
            let owner = character(uuid, life, clock)?;
            roster.profiles.insert(
                uuid,
                Profile {
                    standing: Standing {
                        owner,
                        reputation: Reputation::default(),
                    },
                    dead: life.died_at.is_some(),
                },
            );
        }
        Ok(roster)
    }

    /// Capture after advance(clock), with online lives folded into the map.
    /// Preserve lazy ledgers at their own tick. Never wake or restock on save.
    pub fn snapshot(
        &self,
        clock: WorldClock,
        lives: &BTreeMap<Uuid, CharacterLife>,
    ) -> Result<Snapshot, Error> {
        if self.now != clock.elapsed_ticks() {
            return Err(Error::InvalidClock);
        }
        if self.profiles.len() != lives.len() {
            return Err(Error::InvalidLife);
        }
        let mut scores = Vec::with_capacity(lives.len());
        for (&uuid, &life) in lives {
            let owner = character(uuid, life, clock)?;
            let profile = self.profiles.get(&uuid).ok_or(Error::InvalidLife)?;
            if profile.standing.owner != owner || profile.dead != life.died_at.is_some() {
                return Err(Error::InvalidLife);
            }
            let reputation = profile.standing.reputation;
            scores.push(ScoreRecord {
                uuid,
                generation: life.generation,
                valley_aid: reputation.score(Faction::ValleyAid),
                road_crew: reputation.score(Faction::RoadCrew),
            });
        }
        Ok(Snapshot {
            seed: self.seed,
            as_of: self.now,
            scores,
            residents: self
                .ids
                .keys()
                .map(|&id| self.read(id).expect("indexed resident").into())
                .collect(),
        })
    }

    /// Build privately, then publish only the complete result. Missing home
    /// terrain is a load error. No generation, relocation or record skipping.
    pub fn restore(
        seed: u64,
        clock: WorldClock,
        lives: &BTreeMap<Uuid, CharacterLife>,
        snapshot: &Snapshot,
        terrain: &Grid,
        external: External<'_>,
    ) -> Result<Self, Error> {
        if snapshot.seed != seed {
            return Err(Error::WrongSeed);
        }
        if snapshot.as_of != clock.elapsed_ticks() {
            return Err(Error::InvalidClock);
        }
        external.budget(snapshot.residents.len())?;
        if snapshot.scores.len() != lives.len() {
            return Err(Error::InvalidLife);
        }
        let mut roster = Self::from_v28(seed, clock, lives)?;
        let mut seen = BTreeSet::new();
        for record in &snapshot.scores {
            let profile = roster
                .profiles
                .get_mut(&record.uuid)
                .ok_or(Error::InvalidLife)?;
            if !seen.insert(record.uuid) || profile.standing.owner.generation() != record.generation
            {
                return Err(Error::InvalidLife);
            }
            profile.standing.reputation =
                Reputation::from_scores(record.valley_aid, record.road_crew)
                    .ok_or(Error::InvalidScores)?;
        }
        for &record in &snapshot.residents {
            roster.restore_one(record, terrain, external)?;
        }
        // Earlier ledger ticks are legal. Rebuild *all* claim indices before
        // catching up, so file order cannot decide the settlement order.
        roster.advance(clock)?;
        Ok(roster)
    }

    fn restore_one(
        &mut self,
        record: ResidentRecord,
        terrain: &Grid,
        external: External<'_>,
    ) -> Result<(), Error> {
        let identity = record.patrol.identity;
        if !identity.available(self.seed, |id, uuid| {
            self.taken(id, uuid) || (external.taken)(id, uuid)
        }) {
            return Err(Error::Conflict);
        }
        if !terrain.has_column(identity.home) {
            return Err(Error::InvalidPatrol);
        }
        let patrol =
            Patrol::restore(self.seed, record.patrol, terrain).ok_or(Error::InvalidPatrol)?;
        let area = actor_bounds(record.patrol.position);
        if self.occupied(area) || (external.occupied)(area) {
            return Err(Error::Conflict);
        }
        let ledger =
            record.checked_ledger(self.now, |owner| self.living(owner).map(|s| s.owner))?;
        self.insert(patrol, ledger, record.revision);
        Ok(())
    }
}

impl ResidentRecord {
    /// The archive can resolve only the recorded generation. World restore
    /// must additionally reject a claimant who is no longer alive.
    pub(crate) fn checked_ledger(
        &self,
        now: u64,
        resolve: impl FnOnce(Character) -> Result<Character, Error>,
    ) -> Result<Relief, Error> {
        let record = self;
        let identity = record.patrol.identity;
        let stock =
            Stock::from_fields(record.faction_id, record.stock).map_err(|_| Error::InvalidStock)?;
        if stock.faction() != identity.faction {
            return Err(Error::InvalidStock);
        }
        let owner = match record.phase {
            Phase::Active(request) => request.claim.map(|c| resolve(c.owner)).transpose()?,
            Phase::Waiting { .. } => None,
        };
        let ledger = Relief::restore(
            Fields {
                stock,
                created_at: record.created_at,
                tick: record.tick,
                serial: record.serial,
                phase: record.phase,
            },
            now,
            owner,
        )?;
        // The roster always starts with a funded first notice. A revision
        // counts observable publications, not elapsed ticks. A conservative
        // upper bound allows one full stack of trades per supply interval,
        // plus issue, acceptance and closure per serial and each arrival.
        // This also excludes forged near-overflow revisions that could
        // otherwise strand an accepted claim at its deadline.
        let periods = (record.tick - record.created_at) / relief::SUPPLY_TICKS;
        let max_revision =
            (periods + 1) * (u64::from(exa_model::item::ITEM_STACK_LIMIT) + 1) + 3 * record.serial;
        if record.serial == 0 || !(1..=max_revision).contains(&record.revision) {
            return Err(Error::InvalidRevision);
        }
        // Compare against creation, never against a ledger advanced to the
        // snapshot clock. Sleeping residents can still hold the original offer.
        if record.revision == 1 || (record.serial == 1 && ledger.request().is_some()) {
            let initial = Relief::new(Stock::new(identity.faction), record.created_at)?;
            if record.revision == 1 && changed(initial, ledger) {
                return Err(Error::InvalidRevision);
            }
            // Accepting or trading may change the claim and stock, but the
            // first notice retains its original opening and promised amount.
            let notice = |state: Relief| state.request().map(|r| (r.opened_at, r.quantity));
            if notice(ledger) != notice(initial) {
                return Err(Error::Relief(relief::Error::InvalidState));
            }
        }
        ledger.check_resident_cooldown()?;
        Ok(ledger)
    }
}
