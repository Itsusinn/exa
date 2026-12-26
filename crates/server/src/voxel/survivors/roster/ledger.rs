//! Resident ledgers, their claim indices and the current generation's standing.
use super::*;
use std::collections::{btree_map, hash_map};

mod panel;
mod settlement;
#[cfg(test)]
mod tests;

pub use panel::{Action, Panel, Prepared};

fn claim(ledger: Relief) -> Option<(Character, u64)> {
    Some((ledger.request()?.claim?.owner, ledger.deadline()?))
}

pub(super) fn changed(before: Relief, after: Relief) -> bool {
    let mut fields = before.fields();
    fields.tick = after.fields().tick;
    fields != after.fields()
}

/// Only the changed ledger and its checked revision need staging.
struct LedgerChange {
    id: u32,
    after: Relief,
    revision: u64,
}

impl Resident {
    fn stage(&self, id: u32, after: Relief) -> Result<LedgerChange, Error> {
        let revision = self
            .revision
            .checked_add(u64::from(changed(self.ledger, after)))
            .filter(|&revision| revision < u64::MAX)
            .ok_or(Error::InvalidRevision)?;
        Ok(LedgerChange {
            id,
            after,
            revision,
        })
    }
}

impl Roster {
    pub fn pending(&self, owner: Character) -> impl Iterator<Item = u32> + '_ {
        self.claims.get(&owner).into_iter().flatten().copied()
    }

    pub(super) fn index(&mut self, id: u32, ledger: Relief) {
        if let Some((owner, due)) = claim(ledger) {
            self.insert_claim(id, owner, due);
        }
    }

    fn insert_claim(&mut self, id: u32, owner: Character, due: u64) {
        self.deadlines.insert((due, id));
        self.claims.entry(owner).or_default().insert(id);
    }

    fn remove_claim(&mut self, id: u32, owner: Character, due: u64) {
        self.deadlines.remove(&(due, id));
        let hash_map::Entry::Occupied(mut claims) = self.claims.entry(owner) else {
            unreachable!("indexed owner");
        };
        claims.get_mut().remove(&id);
        if claims.get().is_empty() {
            claims.remove();
        }
    }

    /// No fallible work remains once a batch starts publishing. A trade or
    /// calendar refresh can change stock without changing either claim index.
    fn publish(&mut self, change: LedgerChange) {
        let LedgerChange {
            id,
            after,
            revision,
        } = change;
        let entry = self.write(id);
        let previous = claim(entry.ledger);
        entry.ledger = after;
        entry.revision = revision;
        let current = claim(after);
        if previous == current {
            return;
        }
        if let Some((owner, due)) = previous {
            self.remove_claim(id, owner, due);
        }
        if let Some((owner, due)) = current {
            self.insert_claim(id, owner, due);
        }
    }

    fn publish_standing(&mut self, actor: Standing) {
        self.profiles
            .get_mut(&actor.owner.uuid())
            .expect("validated owner")
            .standing = actor;
    }

    fn current_profile(&self, owner: Character) -> Option<&Profile> {
        self.profiles
            .get(&owner.uuid())
            .filter(|p| p.standing.owner == owner)
    }

    pub fn standing(&self, owner: Character) -> Option<Standing> {
        Some(self.current_profile(owner)?.standing)
    }

    /// Check one authoritative life without exposing the derived profile
    /// or walking the other players. A retired generation can reconnect.
    pub(crate) fn check_life(&self, uuid: Uuid, life: CharacterLife) -> Result<Character, Error> {
        let owner = Character::new(uuid, life.generation).ok_or(Error::InvalidLife)?;
        let profile = self.current_profile(owner).ok_or(Error::InvalidLife)?;
        if profile.dead != life.died_at.is_some() {
            return Err(Error::InvalidLife);
        }
        Ok(owner)
    }

    pub(super) fn living(&self, owner: Character) -> Result<Standing, Error> {
        self.current_profile(owner)
            .filter(|p| !p.dead)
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
        let full = self.profiles.len() >= MAX_PROFILES;
        let fresh = Profile {
            standing: Standing {
                owner,
                reputation: Reputation::default(),
            },
            dead: false,
        };
        match self.profiles.entry(uuid) {
            btree_map::Entry::Vacant(slot) => {
                if life.generation != 1 {
                    return Err(Error::InvalidLife);
                }
                if full {
                    return Err(Error::Capacity);
                }
                slot.insert(fresh);
            }
            btree_map::Entry::Occupied(mut slot) => {
                let profile = slot.get();
                let retired = profile.standing.owner;
                if !profile.dead
                    || retired.generation().checked_add(1) != Some(life.generation)
                    || self.claims.contains_key(&retired)
                {
                    return Err(Error::InvalidLife);
                }
                slot.insert(fresh);
            }
        }
        Ok(owner)
    }
}
