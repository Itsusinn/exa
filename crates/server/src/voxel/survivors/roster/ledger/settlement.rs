//! Calendar defaults settle independently of a subsequent retirement or action.
use super::*;

#[derive(Default)]
struct Defaults {
    changes: Vec<LedgerChange>,
    scores: HashMap<Character, Standing>,
}

impl Roster {
    /// Process only due claims in (deadline, network ID) order. Restore can
    /// have just populated the deadline index even when the clock is unchanged.
    pub fn advance(&mut self, clock: WorldClock) -> Result<(), Error> {
        let now = clock.elapsed_ticks();
        if !(self.now..=relief::MAX_TICK).contains(&now) {
            return Err(Error::InvalidClock);
        }
        let batch = self.due_defaults(now)?;
        for change in batch.changes {
            self.publish(change);
        }
        for actor in batch.scores.into_values() {
            self.publish_standing(actor);
        }
        self.now = now;
        Ok(())
    }

    fn due_defaults(&self, now: u64) -> Result<Defaults, Error> {
        let mut batch = Defaults::default();
        for &(_, id) in self.deadlines.range(..=(now, u32::MAX)) {
            let entry = self.read(id).ok_or(Error::Stale)?;
            let (owner, _) = claim(entry.ledger).ok_or(Error::Stale)?;
            // Later claims start from this generation's last staged penalty.
            let actor = match batch.scores.entry(owner) {
                hash_map::Entry::Occupied(slot) => slot.into_mut(),
                hash_map::Entry::Vacant(slot) => slot.insert(self.living(owner)?),
            };
            let update = entry.ledger.advance(now, Some(*actor))?;
            *actor = update.default.ok_or(Error::Stale)?;
            batch.changes.push(entry.stage(id, update.after)?);
        }
        Ok(batch)
    }

    /// Call at permanent death before installing another life. Failure to
    /// close a remaining claim leaves the calendar batch committed.
    pub fn retire(&mut self, clock: WorldClock, owner: Character) -> Result<(), Error> {
        self.advance(clock)?;
        let (changes, standing) = self.retirement(owner)?;
        for change in changes {
            self.publish(change);
        }
        self.profiles.insert(
            owner.uuid(),
            Profile {
                standing,
                dead: true,
            },
        );
        Ok(())
    }

    fn retirement(&self, owner: Character) -> Result<(Vec<LedgerChange>, Standing), Error> {
        let mut actor = self.living(owner)?;
        let mut changes = Vec::new();
        for id in self.pending(owner) {
            let entry = self.read(id).ok_or(Error::Stale)?;
            let ledger = entry.ledger.advance(self.now, Some(actor))?.after;
            let (after, latest) = ledger.preview_death(self.now, ledger.fields().serial, actor)?;
            changes.push(entry.stage(id, after)?);
            actor = latest;
        }
        Ok((changes, actor))
    }
}
