//! Cross-archive checks run on the writer's captured records or a private
//! loading world. Neither path treats a saved player position as a reservation.
use super::*;
use crate::{
    entity_data::EntityData, items::InstanceCheck, player_data::PlayerData,
    voxel::survivors::actor_bounds,
};
use exa_protocol::{column_at, valid_position};
use exa_simulation::equipment::CollisionBox;
use std::collections::{HashMap, HashSet};

#[cfg(test)]
mod tests;

/// One generation, after industry restoration and the ordinary inventory,
/// remains and life checks. Construction stays inside the server so the
/// ownership index need not become part of its public API.
pub struct WorldFacts<'a> {
    pub(crate) terrain: &'a Grid,
    pub(crate) lives: &'a BTreeMap<[u8; 16], CharacterLife>,
    pub(crate) entities: &'a [EntityData],
    pub(crate) instances: &'a mut InstanceCheck,
}

impl WorldFacts<'_> {
    /// Writer: pass the online and offline profile union, plus living feet
    /// only (including guests and the staged dismounts, never seated poses).
    /// This operation only reads the writer's temporary instance index.
    pub fn audit<'a>(
        &self,
        expected: Checkpoint<'_>,
        data: &Data,
        players: impl IntoIterator<Item = &'a PlayerData>,
        walking: &[[f32; 3]],
    ) -> Result<()> {
        self.stage(expected, data.clone(), players, walking)?;
        Ok(())
    }

    /// Loader: no live sessions exist yet. Register cargo as the last
    /// fallible operation, then the caller can install the complete result.
    pub fn restore<'a>(
        self,
        expected: Checkpoint<'_>,
        data: Data,
        players: impl IntoIterator<Item = &'a PlayerData>,
    ) -> Result<Restored> {
        let restored = self.stage(expected, data, players, &[])?;
        self.instances.register_fleet(&restored.fleet)?;
        Ok(restored)
    }

    fn stage<'a>(
        &self,
        expected: Checkpoint<'_>,
        data: Data,
        players: impl IntoIterator<Item = &'a PlayerData>,
        walking: &[[f32; 3]],
    ) -> Result<Restored> {
        let mut uuids = HashSet::new();
        for player in players {
            ensure!(uuids.insert(player.uuid), "duplicate player UUID");
        }
        if expected.mode == GameMode::Survival {
            ensure!(
                uuids.len() == self.lives.len() && self.lives.keys().all(|id| uuids.contains(id)),
                "frontier player and life UUID sets differ"
            );
        }

        ensure!(self.entities.len() <= MAX_ENTITIES, "too many zombies");
        let mut ids = HashSet::new();
        let mut bodies = Bodies::default();
        for entity in self.entities {
            let (actor, body) = entity.restore(expected.world_tick)?;
            // Upstream archives already validate their own keys. Reserve the
            // union without imposing new disjointness on pre-frontier facts.
            ids.insert(actor.id);
            uuids.insert(entity.uuid);
            bodies.insert(body.position);
        }
        for &position in walking {
            ensure!(valid_position(position), "invalid active player position");
            bodies.insert(position);
        }
        let taken = |uuid: &[u8; 16]| uuids.contains(uuid) || self.instances.contains(uuid);
        data.restore(
            expected,
            self.terrain,
            self.lives,
            taken,
            External {
                other_entities: self.entities.len(),
                taken: &|id, uuid| ids.contains(&id) || taken(&uuid),
                occupied: &|area| bodies.occupied(area),
            },
        )
    }
}

/// Index every column touched by a body, including across zero. A shared
/// boundary can add a candidate but the narrow phase requires penetration.
#[derive(Default)]
struct Bodies(HashMap<[i32; 2], Vec<CollisionBox>>);

fn columns(area: CollisionBox) -> impl Iterator<Item = [i32; 2]> {
    let [x0, z0] = column_at(area.min);
    let [x1, z1] = column_at(area.max);
    (x0..=x1).flat_map(move |x| (z0..=z1).map(move |z| [x, z]))
}

impl Bodies {
    fn insert(&mut self, position: [f32; 3]) {
        let body = actor_bounds(position);
        for column in columns(body) {
            self.0.entry(column).or_default().push(body);
        }
    }

    fn occupied(&self, area: CollisionBox) -> bool {
        columns(area)
            .filter_map(|key| self.0.get(&key))
            .flatten()
            .any(|body| body.overlaps(&area))
    }
}
