use super::VoxelWorld;
use anyhow::ensure;
use exa_protocol::*;
use exa_simulation::grid::Grid;

#[path = "ecology.rs"]
mod ecology;
#[path = "roads.rs"]
mod roads;
#[path = "structures.rs"]
mod structures;
#[path = "towns.rs"]
pub(super) mod towns;

/// Highest dry, walkable surface with sky above and room for a player.
pub(super) fn standing_position(map: &Grid, x: i32, z: i32) -> Option<[f32; 3]> {
    for y in (0..WORLD_HEIGHT).rev() {
        let block = map.get([x, y, z]);
        if block == AIR {
            continue;
        }
        if matches!(
            block,
            255 | WATER
                | ICE
                | WOOD
                | LEAVES
                | BIRCH_WOOD
                | BIRCH_LEAVES
                | PINE_WOOD
                | PINE_LEAVES
                | CHEST
        ) || block_parts(block).is_some()
            || y + 3 >= WORLD_HEIGHT
        {
            return None;
        }
        let position = [x as f32 + 0.5, (y + 1) as f32, z as f32 + 0.5];
        return (!exa_simulation::overlaps_grid(position, map)).then_some(position);
    }
    None
}

pub(super) fn spawn_sites(map: &Grid) -> Vec<[f32; 3]> {
    // Search only the bounded initial region; exploration must not move /spawn.
    let mut cells = Vec::new();
    for [cx, cz] in map.columns() {
        if !(-4..8).contains(&cx) || !(-4..8).contains(&cz) {
            continue;
        }
        for z in cz * 16..cz * 16 + 16 {
            for x in cx * 16..cx * 16 + 16 {
                cells.push([x, z]);
            }
        }
    }
    cells.sort_by_key(|p| {
        let [x, z] = p.map(|v| v.div_euclid(16));
        (
            (-x).max(x - 3).max(-z).max(z - 3).max(0),
            (p[0] - 28).pow(2) + (p[1] - 32).pow(2),
            p[1],
            p[0],
        )
    });
    cells
        .into_iter()
        .filter_map(|[x, z]| standing_position(map, x, z))
        .collect()
}

/// World generation could not place the initial population on safe terrain.
#[derive(Debug)]
pub struct InsufficientSpawnLand;

impl std::fmt::Display for InsufficientSpawnLand {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.write_str("Not enough safe land in the spawn area. Try a different world seed.")
    }
}

impl std::error::Error for InsufficientSpawnLand {}

pub(super) fn generate(world: &mut VoxelWorld) -> anyhow::Result<()> {
    // Usually the first 4x4 columns suffice. Expand only if the origin is water
    // or lacks safe ground. Never create an artificial island/platform fallback.
    for radius in 0..=4 {
        for z in -radius..4 + radius {
            for x in -radius..4 + radius {
                world.ensure_column([x, z])?;
            }
        }
        // No provisional origin during expansion. All bootstrap columns
        // belong exclusively to the existing natural spawn procedure.
        let sites = spawn_sites(&world.terrain);
        if sites.len() >= 64 {
            world.spawn_sites = sites;
            return Ok(());
        }
    }
    Err(InsufficientSpawnLand.into())
}

pub(super) fn validate_structures() -> anyhow::Result<()> {
    structures::catalog().map(|_| ())
}

impl VoxelWorld {
    /// Only the authority creates inventory. Stage all eight sections and all
    /// anchors before exposing any of them to streaming or checkpoints.
    pub(super) fn ensure_column(&mut self, c: [i32; 2]) -> anyhow::Result<()> {
        if !valid_column(c) || self.terrain.has_column(c) {
            return Ok(());
        }
        let patch = self.towns.roads.patch(c)?;
        self.commit_column(c, &patch)
    }

    pub(super) fn try_column(&mut self, c: [i32; 2]) -> anyhow::Result<bool> {
        if !valid_column(c) || self.terrain.has_column(c) {
            return Ok(true);
        }
        let Some(patch) = self.towns.roads.request(c) else {
            return Ok(false);
        };
        self.commit_column(c, &patch)?;
        Ok(true)
    }

    #[cfg(test)]
    pub(super) fn warm_region(&self, c: [i32; 2]) {
        self.towns.roads.patch(c).unwrap();
    }

    fn commit_column(
        &mut self,
        c: [i32; 2],
        patch: &super::road_network::RoadPatch,
    ) -> anyhow::Result<()> {
        #[cfg(test)]
        let commit_start = self
            .distant
            .costs
            .as_ref()
            .map(|_| std::time::Instant::now());
        let mut containers = Vec::new();
        let start = self.towns.start(c);
        let mut blocks = generate_column(
            self.world_seed,
            c,
            start.as_ref().map(|(_, layout)| layout.as_ref()),
            Some(&mut containers),
        )?;
        roads::paint(
            &self.towns.roads,
            c,
            &mut blocks,
            start.as_ref().map(|(_, t)| t.as_ref()),
            patch,
        )?;
        let mut staged = Grid::unknown();
        for (y, section) in blocks.as_chunks::<4096>().0.iter().enumerate() {
            let origin = [c[0] * 16, y as i32 * 16, c[1] * 16];
            ensure!(
                !self.terrain.blocks.contains_key(&origin) && staged.apply_chunk(origin, section),
                "invalid or partially explored column"
            );
        }
        ensure!(staged.has_column(c), "incomplete column");
        for chest in &containers {
            ensure!(
                !self.containers.contains_key(&chest.position)
                    && container_block(staged.get(chest.position)),
                "conflicting structure container"
            );
            for tool in chest.items.iter().filter_map(|i| i.instance) {
                ensure!(
                    !self.restored_instances.contains(&tool.uuid),
                    "structure tool already exists in archive"
                );
            }
        }
        let zombie = self.spawn_sites.first().and_then(|&spawn| {
            super::population::zombie_candidate(self.world_seed, c, &staged, &containers, spawn)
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
            self.npcs.spawn((super::Npc::zombie(
                candidate.network_id,
                candidate.uuid,
                candidate.position,
            ),));
        }
        self.distant.invalidate(c);
        #[cfg(test)]
        if let (Some(costs), Some(start)) = (&mut self.distant.costs, commit_start) {
            costs.commit_ns += start.elapsed().as_nanos() as u64;
            costs.commits += 1;
        }
        Ok(())
    }
}

/// Geometry-only fixture helper, never used to explore an authoritative world.
#[cfg(test)]
pub(super) fn ensure_column(map: &mut Grid, seed: u64, c: [i32; 2]) -> anyhow::Result<()> {
    if map.has_column(c) || !valid_column(c) {
        return Ok(());
    }
    let blocks = build_column(seed, c)?;
    for (y, section) in blocks.as_chunks::<4096>().0.iter().enumerate() {
        map.apply_chunk([c[0] * 16, y as i32 * 16, c[1] * 16], section);
    }
    Ok(())
}

#[cfg(test)]
pub(super) fn build_column(seed: u64, c: [i32; 2]) -> anyhow::Result<Vec<u8>> {
    thread_local! {static PREVIEW:std::cell::RefCell<Option<(u64,std::sync::Arc<towns::Towns>)>>=const{std::cell::RefCell::new(None)};}
    PREVIEW.with_borrow_mut(|cache| {
        if cache.as_ref().is_none_or(|(s, _)| *s != seed) {
            *cache = Some((seed, towns::Towns::new(seed, Default::default())?));
        }
        preview(seed, c, &cache.as_ref().unwrap().1)
    })
}

/// A pure preview uses exactly the same terrain and structures as exploration.
/// The caller decides whether to commit these blocks to the world.
pub(super) fn preview(seed: u64, c: [i32; 2], towns: &towns::Towns) -> anyhow::Result<Vec<u8>> {
    let start = towns.start(c);
    let mut blocks = generate_column(
        seed,
        c,
        start.as_ref().map(|(_, layout)| layout.as_ref()),
        None,
    )?;
    let patch = towns.roads.patch(c)?;
    roads::paint(
        &towns.roads,
        c,
        &mut blocks,
        start.as_ref().map(|(_, t)| t.as_ref()),
        &patch,
    )?;
    Ok(blocks)
}

fn generate_column(
    seed: u64,
    c: [i32; 2],
    layout: Option<&super::town_layout::TownLayout>,
    mut containers: Option<&mut Vec<ContainerSnapshot>>,
) -> anyhow::Result<Vec<u8>> {
    anyhow::ensure!(valid_column(c), "invalid terrain column");
    let mut blocks = ecology::column(seed, c);
    structures::apply_column(seed, c, &mut blocks, containers.as_deref_mut())?;
    if let Some(layout) = layout {
        structures::paint_town(seed, c, layout, &mut blocks, containers)?;
    }
    Ok(blocks)
}
