//! Shared terrain painting and authority-only publication of complete columns.
use super::{generate_column, roads, towns, VoxelWorld};
use crate::voxel::road_network::RoadPatch;
use anyhow::{ensure, Result};
use exa_model::palette::CELLS;
use exa_protocol::{
    container_block, valid_column, ContainerSnapshot, CHUNK_EDGE, SECTIONS_PER_COLUMN,
};
use exa_simulation::grid::Grid;
use std::{collections::BTreeSet, sync::Arc};

/// Preview workers may wait for roads. Live exploration hands over an already available patch.
enum Request {
    Preview,
    Explore(Arc<RoadPatch>),
}

struct GeneratedColumn {
    coord: [i32; 2],
    blocks: Vec<u8>,
    start: Option<towns::Start>,
    containers: Vec<ContainerSnapshot>,
}

impl GeneratedColumn {
    fn paint(seed: u64, coord: [i32; 2], towns: &towns::Towns, request: Request) -> Result<Self> {
        let start = towns.start(coord);
        let layout = start.as_ref().map(|(_, layout)| layout.as_ref());
        let mut containers = Vec::new();
        let stock = matches!(request, Request::Explore(_)).then_some(&mut containers);
        let mut blocks = generate_column(seed, coord, layout, stock)?;
        let patch = match request {
            Request::Preview => towns.roads.patch(coord)?,
            Request::Explore(ready) => ready,
        };
        roads::paint(&towns.roads, coord, &mut blocks, layout, &patch)?;
        Ok(Self {
            coord,
            blocks,
            start,
            containers,
        })
    }

    fn stage(&self, world: &VoxelWorld) -> Result<Grid> {
        ensure!(
            self.blocks.len() == CELLS * SECTIONS_PER_COLUMN,
            "incomplete column"
        );
        let [x, z] = self.coord;
        let mut staged = Grid::unknown();
        for (y, section) in self.blocks.as_chunks::<CELLS>().0.iter().enumerate() {
            let origin = [x * CHUNK_EDGE, y as i32 * CHUNK_EDGE, z * CHUNK_EDGE];
            ensure!(
                !world.terrain.blocks.contains_key(&origin) && staged.apply_chunk(origin, section),
                "invalid or partially explored column"
            );
        }
        let mut positions = BTreeSet::new();
        for chest in &self.containers {
            ensure!(
                !world.containers.contains_key(&chest.position)
                    && container_block(staged.get(chest.position))
                    && positions.insert(chest.position),
                "conflicting structure container"
            );
            for tool in chest.items.iter().filter_map(|i| i.instance) {
                ensure!(
                    !world.restored_instances.contains(&tool.uuid),
                    "structure tool already exists in archive"
                );
            }
        }
        Ok(staged)
    }
}

/// Preview never rolls loot, pins a town or publishes exploration.
pub(in crate::voxel) fn preview(seed: u64, c: [i32; 2], towns: &towns::Towns) -> Result<Vec<u8>> {
    Ok(GeneratedColumn::paint(seed, c, towns, Request::Preview)?.blocks)
}

impl VoxelWorld {
    /// Only the authority creates inventory. Stage all eight sections and all
    /// anchors before exposing any of them to streaming or checkpoints.
    pub(in crate::voxel) fn ensure_column(&mut self, c: [i32; 2]) -> Result<()> {
        if !valid_column(c) || self.terrain.has_column(c) {
            return Ok(());
        }
        let patch = self.towns.roads.patch(c)?;
        self.commit_column(c, patch)
    }

    pub(in crate::voxel) fn try_column(&mut self, c: [i32; 2]) -> Result<bool> {
        if !valid_column(c) || self.terrain.has_column(c) {
            return Ok(true);
        }
        let Some(patch) = self.towns.roads.request(c) else {
            return Ok(false);
        };
        self.commit_column(c, patch)?;
        Ok(true)
    }

    #[cfg(test)]
    pub(in crate::voxel) fn warm_region(&self, c: [i32; 2]) {
        self.towns.roads.patch(c).unwrap();
    }

    fn commit_column(&mut self, c: [i32; 2], patch: Arc<RoadPatch>) -> Result<()> {
        #[cfg(test)]
        let commit_start = self
            .distant
            .costs
            .as_ref()
            .map(|_| std::time::Instant::now());
        let column =
            GeneratedColumn::paint(self.world_seed, c, &self.towns, Request::Explore(patch))?;
        self.publish_column(column)?;
        #[cfg(test)]
        if let (Some(costs), Some(start)) = (&mut self.distant.costs, commit_start) {
            costs.commit_ns += start.elapsed().as_nanos() as u64;
            costs.commits += 1;
        }
        Ok(())
    }

    fn publish_column(&mut self, column: GeneratedColumn) -> Result<()> {
        let staged = column.stage(self)?;
        let GeneratedColumn {
            coord: c,
            start,
            containers,
            ..
        } = column;
        let zombie = self.spawn_sites.first().and_then(|&spawn| {
            crate::voxel::population::zombie_candidate(
                self.world_seed,
                c,
                &staged,
                &containers,
                spawn,
            )
            .filter(|candidate| self.can_populate(candidate, &containers))
        });
        // Last fallible step. Residents need the still-unexplored grid and
        // this exact road-painted column, including its reserved R4 slot.
        self.publish_residents(c, &staged, &containers, zombie)?;
        if let Some(start) = start {
            self.towns.commit(start);
        }
        self.terrain.blocks.extend(staged.blocks);
        self.containers
            .extend(containers.into_iter().map(|c| (c.position, c)));
        if let Some(candidate) = zombie {
            self.npcs.spawn((crate::voxel::Npc::zombie(
                candidate.network_id,
                candidate.uuid,
                candidate.position,
            ),));
        }
        self.distant.invalidate(c);
        Ok(())
    }
}

#[cfg(test)]
mod tests;
