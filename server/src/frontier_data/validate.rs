//! Local invariants only. The public C1a/C1b restore paths also require
//! terrain, lives and reservations, and run separately before publication.
use super::*;
use crate::{
    items::{self, InstanceCheck},
    voxel::{
        fleet::{VehicleId, MAX_ID, MAX_REVISION},
        survivors::{patrol::Patrol, roster::Error},
    },
};
use exa_model::{
    community::Reputation,
    item::{ItemRegistry, MAX_ITEM_KEY},
    relief::Character,
    vehicle::VehicleAssembly,
};
use exa_simulation::vehicle::VehiclePose;
use std::collections::BTreeSet;

impl Data {
    pub(super) fn validate(&self, c: Checkpoint<'_>) -> Result<()> {
        c.check()?;
        ensure!(self.counts()? == c.counts, "frontier record count mismatch");
        ensure!(
            self.roster.seed == c.seed && self.roster.as_of == c.clock.elapsed_ticks(),
            "roster checkpoint mismatch"
        );
        let tools = check_fleet(&self.fleet)?;
        self.energy.check(&self.fleet)?;

        let mut profiles = BTreeMap::new();
        for s in &self.roster.scores {
            let owner = Character::new(s.uuid, s.generation).context("invalid score owner")?;
            Reputation::from_scores(s.valley_aid, s.road_crew).context("invalid reputation")?;
            ensure!(
                !tools.contains(&s.uuid) && profiles.insert(s.uuid, owner).is_none(),
                "duplicate profile UUID"
            );
        }
        let mut ids = BTreeSet::new();
        let mut uuids = BTreeSet::new();
        for r in &self.roster.residents {
            let key = r.patrol.identity;
            ensure!(
                key.available(c.seed, |id, uuid| !ids.insert(id)
                    || !uuids.insert(uuid)
                    || tools.contains(&uuid)
                    || profiles.contains_key(&uuid)),
                "invalid or conflicting resident identity"
            );
            ensure!(
                Patrol::valid_structure(c.seed, r.patrol),
                "invalid patrol structure"
            );
            r.checked_ledger(self.roster.as_of, |owner| {
                profiles
                    .get(&owner.uuid())
                    .copied()
                    .filter(|&who| who == owner)
                    .ok_or(Error::InvalidLife)
            })
            .map_err(|e| anyhow::anyhow!("resident ledger: {e:?}"))?;
        }
        Ok(())
    }
}

fn check_fleet(fleet: &FleetSnapshot) -> Result<InstanceCheck> {
    ensure!(
        (1..=MAX_ID + 1).contains(&fleet.next_id),
        "invalid next vehicle ID"
    );
    let mut ids = BTreeSet::new();
    let mut tools = InstanceCheck::default();
    let registry = items::registry()?;
    for v in &fleet.vehicles {
        let id = VehicleId::new(v.id).map_err(|e| anyhow::anyhow!("vehicle ID: {e:?}"))?;
        ensure!(
            v.id < fleet.next_id && ids.insert(id),
            "invalid or duplicate vehicle ID"
        );
        ensure!(
            (1..=MAX_REVISION).contains(&v.revision),
            "invalid vehicle revision"
        );
        VehiclePose::new(v.position, v.yaw).map_err(|e| anyhow::anyhow!("vehicle pose: {e:?}"))?;
        let assembly = VehicleAssembly::from_fields(v.assembly)
            .map_err(|e| anyhow::anyhow!("vehicle assembly: {e:?}"))?;
        for (slot, item) in v.cargo.iter().enumerate() {
            let Some(item) = item else { continue };
            ensure!(slot < assembly.cargo_slots(), "cargo without box");
            let key = &item.item_id;
            ensure!(
                key.len() <= MAX_ITEM_KEY
                    && ItemRegistry::valid_saved_id(key)
                    && (1..=registry.stack_limit(key)).contains(&item.quantity),
                "invalid cargo stack"
            );
            tools.check(key, item.quantity, item.instance)?;
        }
    }
    Ok(tools)
}
