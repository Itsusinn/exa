//! Resolve template blocks before checking references. Validate each structure's
//! entire set of alternatives before checking its anchors against those pieces.
use super::{loot, rotate, Catalog, Definition, Fill, Piece, Template};
use anyhow::{ensure, Context, Result};
use exa_protocol::{container_block, BLOCK_IDS, CHUNK_EDGE};
use std::collections::BTreeSet;

impl Catalog {
    pub(super) fn resolve_and_validate(&mut self) -> Result<()> {
        ensure!(self.version == 1, "unsupported structure catalog version");
        let placement = &self.placement;
        ensure!(
            (8..=128).contains(&placement.spacing)
                && (4..placement.spacing).contains(&placement.separation),
            "invalid structure spacing/separation"
        );
        ensure!(
            (1..=128).contains(&self.templates.len()),
            "invalid template count"
        );
        for (name, template) in &mut self.templates {
            template.resolve_blocks(name)?;
        }
        ensure!(
            (1..=32).contains(&self.structures.len()),
            "invalid structure count"
        );
        let mut ids = BTreeSet::new();
        for definition in &self.structures {
            ensure!(
                loot::valid_key(&definition.id) && ids.insert(&definition.id),
                "duplicate/empty structure ID"
            );
            definition.validate_layout(self)?;
            self.validate_anchors(definition)?;
        }
        self.validate_town_rooms()
    }
}

impl Template {
    fn resolve_blocks(&mut self, name: &str) -> Result<()> {
        ensure!(
            !name.is_empty() && (1..=256).contains(&self.fills.len()),
            "invalid template {name}"
        );
        for fill in &mut self.fills {
            fill.block_id = fill.resolve_block(name)?;
        }
        Ok(())
    }
}

impl Fill {
    fn horizontal_corners(&self) -> [[i32; 2]; 4] {
        let [x0, _, z0] = self.from;
        let [x1, _, z1] = self.to;
        [[x0, z0], [x0, z1], [x1, z0], [x1, z1]]
    }

    fn resolve_block(&self, name: &str) -> Result<u8> {
        ensure!(
            (0..3).all(|i| self.from[i] <= self.to[i]),
            "reversed fill in {name}"
        );
        ensure!(
            [0, 2]
                .into_iter()
                .all(|i| self.from[i] >= -32 && self.to[i] <= 32)
                && self.from[1] >= 0
                && self.to[1] <= 24,
            "template bounds exceeded: {name}"
        );
        let id = BLOCK_IDS
            .iter()
            .position(|id| *id == self.block)
            .with_context(|| format!("unknown block {} in {name}", self.block))?
            as u8;
        // Only explicit anchors may emit stateful blocks.
        ensure!(
            !container_block(id),
            "storage blocks require container generation"
        );
        Ok(id)
    }
}

impl Definition {
    fn validate_layout(&self, catalog: &Catalog) -> Result<()> {
        ensure!(
            (1..=100).contains(&self.weight) && !self.biomes.is_empty(),
            "invalid structure weight/biomes"
        );
        ensure!((0..=12).contains(&self.max_slope), "invalid slope");
        let radius = self.max_distance_from_center;
        ensure!(
            (8..=32).contains(&radius)
                && radius * 2 < (catalog.placement.separation + 1) * CHUNK_EDGE,
            "structure footprints can overlap"
        );
        ensure!((1..=64).contains(&self.pieces.len()), "invalid piece count");
        let mut ids = BTreeSet::new();
        for piece in &self.pieces {
            ensure!(
                loot::valid_key(&piece.id) && ids.insert(&piece.id),
                "invalid or duplicate piece ID"
            );
            piece.validate_placement(self, catalog)?;
        }
        Ok(())
    }

    pub(super) fn on_flat_ground(&self, [x, z]: [i32; 2]) -> bool {
        x.abs().max(z.abs()) <= self.max_distance_from_center - 4
    }
}

impl Piece {
    pub(super) fn site_position(&self, local: [i32; 2]) -> [i32; 2] {
        let [x, z] = rotate(local, self.rotation);
        [x + self.offset[0], z + self.offset[1]]
    }

    pub(super) fn local_position(&self, [x, z]: [i32; 2]) -> [i32; 2] {
        rotate([x - self.offset[0], z - self.offset[1]], 4 - self.rotation)
    }

    fn validate_placement(&self, definition: &Definition, catalog: &Catalog) -> Result<()> {
        let radius = definition.max_distance_from_center;
        ensure!(
            self.rotation < 4 && self.offset.iter().all(|v| (-radius..=radius).contains(v)),
            "invalid piece transform"
        );
        ensure!((1..=32).contains(&self.pool.len()), "invalid template pool");
        for choice in &self.pool {
            ensure!((1..=100).contains(&choice.weight), "invalid pool weight");
            let template = catalog
                .templates
                .get(&choice.template)
                .context("unknown template reference")?;
            ensure!(
                template
                    .fills
                    .iter()
                    .flat_map(Fill::horizontal_corners)
                    .all(|corner| definition.on_flat_ground(self.site_position(corner))),
                "piece outside flat footprint: {}",
                definition.id
            );
        }
        Ok(())
    }
}
