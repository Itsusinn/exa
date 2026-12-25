use super::*;
use exa_model::{community::Offer, relief::Deal};

/// A personalised view. Patrol movement and the passage of time alone do
/// not change revision. Serial comes from ledger.fields().serial.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Panel {
    pub identity: Identity,
    pub revision: u64,
    pub ledger: Relief,
    pub actor: Standing,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Action {
    Accept(u64),
    Deliver(u64),
    Trade(Offer),
}

/// Only the roster can construct this. C4 may stage a bag using deal(), but
/// must recheck eligibility, range, bag and session before the final commit.
#[derive(Debug)]
#[must_use]
pub struct Prepared {
    source: Panel,
    after: Relief,
    actor: Standing,
    deal: Option<Deal>,
}

impl Prepared {
    /// The refreshed inputs for the independent C4 bag calculation.
    pub fn source(&self) -> Panel {
        self.source
    }

    pub fn deal(&self) -> Option<Deal> {
        self.deal
    }

    pub fn standing_after(&self) -> Standing {
        self.actor
    }
}

fn claim(ledger: Relief) -> Option<(Character, u64)> {
    Some((ledger.request()?.claim?.owner, ledger.deadline()?))
}

pub(super) fn changed(before: Relief, after: Relief) -> bool {
    let mut fields = before.fields();
    fields.tick = after.fields().tick;
    fields != after.fields()
}

impl Resident {
    fn revised(self, after: Relief) -> Result<u64, Error> {
        self.revision
            .checked_add(u64::from(changed(self.ledger, after)))
            .filter(|&revision| revision < u64::MAX)
            .ok_or(Error::InvalidRevision)
    }
}

impl Roster {
    pub(super) fn index(&mut self, id: u32, ledger: Relief) {
        if let Some((owner, due)) = claim(ledger) {
            self.deadlines.insert((due, id));
            self.claims.entry(owner).or_default().insert(id);
        }
    }

    fn publish(&mut self, id: u32, after: Relief, revision: u64, standing: Option<Standing>) {
        let entry = self.write(id);
        let previous = claim(entry.ledger);
        entry.ledger = after;
        entry.revision = revision;
        if previous != claim(after) {
            if let Some((owner, due)) = previous {
                self.deadlines.remove(&(due, id));
                let ids = self.claims.get_mut(&owner).expect("indexed owner");
                ids.remove(&id);
                if ids.is_empty() {
                    self.claims.remove(&owner);
                }
            }
            self.index(id, after);
        }
        if let Some(actor) = standing {
            self.profiles
                .get_mut(&actor.owner.uuid())
                .expect("validated owner")
                .standing = actor;
        }
    }

    pub fn pending(&self, owner: Character) -> impl Iterator<Item = u32> + '_ {
        self.claims.get(&owner).into_iter().flatten().copied()
    }

    pub fn standing(&self, owner: Character) -> Option<Standing> {
        let profile = self.profiles.get(&owner.uuid())?;
        (profile.standing.owner == owner).then_some(profile.standing)
    }

    /// Check one authoritative life without exposing the derived profile
    /// or walking the other players. A retired generation can reconnect.
    pub(crate) fn check_life(&self, uuid: Uuid, life: CharacterLife) -> Result<Character, Error> {
        let owner = Character::new(uuid, life.generation).ok_or(Error::InvalidLife)?;
        let profile = self.profiles.get(&uuid).ok_or(Error::InvalidLife)?;
        if profile.standing.owner != owner || profile.dead != life.died_at.is_some() {
            return Err(Error::InvalidLife);
        }
        Ok(owner)
    }

    pub(super) fn living(&self, owner: Character) -> Result<Standing, Error> {
        self.profiles
            .get(&owner.uuid())
            .filter(|p| !p.dead && p.standing.owner == owner)
            .map(|p| p.standing)
            .ok_or(Error::InvalidLife)
    }

    /// Only for first registration or the exact successor of a retired
    /// generation. Reconnect reads the existing standing, never calls this.
    pub fn start_life(&mut self, uuid: Uuid, life: CharacterLife) -> Result<Character, Error> {
        let owner = Character::new(uuid, life.generation).ok_or(Error::InvalidLife)?;
        if self.uuids.contains(&uuid) || life.died_at.is_some() {
            return Err(Error::InvalidLife);
        }
        match self.profiles.get(&uuid) {
            Some(prev)
                if prev.dead
                    && prev.standing.owner.generation().checked_add(1) == Some(life.generation)
                    && !self.claims.contains_key(&prev.standing.owner) => {}
            None if life.generation == 1 => {
                if self.profiles.len() >= MAX_PROFILES {
                    return Err(Error::Capacity);
                }
            }
            _ => return Err(Error::InvalidLife),
        }
        self.profiles.insert(
            uuid,
            Profile {
                standing: Standing {
                    owner,
                    reputation: Reputation::default(),
                },
                dead: false,
            },
        );
        Ok(owner)
    }

    /// Process only due claims in (deadline, network ID) order. Stage the
    /// affected subset so a failure cannot leave half a deadline batch.
    pub fn advance(&mut self, clock: WorldClock) -> Result<(), Error> {
        let now = clock.elapsed_ticks();
        if !(self.now..=relief::MAX_TICK).contains(&now) {
            return Err(Error::InvalidClock);
        }
        let mut scores = HashMap::new();
        let mut updates = Vec::new();
        for &(_, id) in self.deadlines.range(..=(now, u32::MAX)) {
            let entry = self.read(id).ok_or(Error::Stale)?;
            let (owner, _) = claim(entry.ledger).ok_or(Error::Stale)?;
            let actor = *scores.entry(owner).or_insert(self.living(owner)?);
            let update = entry.ledger.advance(now, Some(actor))?;
            let latest = update.default.ok_or(Error::Stale)?;
            scores.insert(owner, latest);
            updates.push((id, update.after, entry.revised(update.after)?, latest));
        }
        for (id, after, revision, latest) in updates {
            self.publish(id, after, revision, Some(latest));
        }
        self.now = now;
        Ok(())
    }

    /// Call at permanent death before installing another life. Already due
    /// defaults are calendar events and are never charged a second time.
    pub fn retire(&mut self, clock: WorldClock, owner: Character) -> Result<(), Error> {
        self.advance(clock)?;
        let mut actor = self.living(owner)?;
        let mut updates = Vec::new();
        for id in self.pending(owner) {
            let entry = self.read(id).ok_or(Error::Stale)?;
            let ledger = entry.ledger.advance(self.now, Some(actor))?.after;
            let (after, latest) = ledger.preview_death(self.now, ledger.fields().serial, actor)?;
            updates.push((id, after, entry.revised(after)?));
            actor = latest;
        }
        for (id, after, revision) in updates {
            self.publish(id, after, revision, None);
        }
        self.profiles.insert(
            owner.uuid(),
            Profile {
                standing: actor,
                dead: true,
            },
        );
        Ok(())
    }

    /// Always settle time first. Even a rejected stale action leaves these
    /// independent world events committed.
    pub fn panel(&mut self, clock: WorldClock, id: u32, owner: Character) -> Result<Panel, Error> {
        self.advance(clock)?;
        let entry = self.read(id).ok_or(Error::Stale)?;
        let claimant = claim(entry.ledger)
            .map(|(who, _)| self.living(who))
            .transpose()?;
        let update = entry.ledger.advance(self.now, claimant)?;
        let revision = entry.revised(update.after)?;
        self.publish(id, update.after, revision, update.default);
        Ok(Panel {
            identity: entry.patrol.facts().identity,
            revision,
            ledger: update.after,
            actor: self.living(owner)?,
        })
    }

    /// Pass the previous server view and the authenticated current owner.
    /// Elapsed time alone is harmless here. Always price against fresh A3 facts.
    pub fn prepare(
        &mut self,
        clock: WorldClock,
        owner: Character,
        expected: Panel,
        action: Action,
    ) -> Result<Prepared, Error> {
        let source = self.panel(clock, expected.identity.network_id, owner)?;
        if expected.identity != source.identity
            || expected.revision != source.revision
            || expected.actor != source.actor
            || expected.ledger.fields().tick > self.now
            || changed(expected.ledger, source.ledger)
        {
            return Err(Error::Stale);
        }
        let ledger = source.ledger;
        let actor = source.actor;
        let (after, actor, deal) = match action {
            Action::Accept(serial) => (ledger.accept(self.now, serial, owner)?, actor, None),
            Action::Deliver(serial) => {
                let (deal, latest) = ledger.preview_delivery(self.now, serial, actor)?;
                (deal.after, latest, Some(deal))
            }
            Action::Trade(offer) => {
                let deal = ledger.preview_trade(self.now, offer, actor.reputation)?;
                (deal.after, actor, Some(deal))
            }
        };
        Ok(Prepared {
            source,
            after,
            actor,
            deal,
        })
    }

    /// Final fallible operation in a synchronous world transaction. Require
    /// the exact source (including tick, claim, serial and both scores). On
    /// success immediately install the checked bag with no intervening work.
    pub fn commit(
        &mut self,
        clock: WorldClock,
        owner: Character,
        prepared: Prepared,
    ) -> Result<(), Error> {
        let id = prepared.source.identity.network_id;
        if self.panel(clock, id, owner)? != prepared.source {
            return Err(Error::Stale);
        }
        let revision = self.read(id).ok_or(Error::Stale)?.revised(prepared.after)?;
        self.publish(id, prepared.after, revision, Some(prepared.actor));
        Ok(())
    }
}
