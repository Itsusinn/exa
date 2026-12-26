//! Storage is placed after the owning room's fills, but before later pieces.
use super::{BuildingUse, Catalog, Definition, Template};
use anyhow::{ensure, Context, Result};
use exa_protocol::{furniture, AIR, WATER};
use std::collections::BTreeSet;

impl Template {
    // Match the final write in paint_room. Explicit air differs from an untouched cell.
    fn block(&self, point: [i32; 3]) -> Option<u8> {
        self.fills
            .iter()
            .rev()
            .find(|f| (0..3).all(|i| (f.from[i]..=f.to[i]).contains(&point[i])))
            .map(|f| f.block_id)
    }

    fn supports_anchor(&self, [x, y, z]: [i32; 3]) -> bool {
        self.block([x, y, z]) == Some(AIR)
            && self
                .block([x, y - 1, z])
                .is_some_and(|b| !matches!(b, AIR | WATER) && furniture(b).is_none())
    }
}

impl Catalog {
    pub(super) fn validate_anchors(&self, definition: &Definition) -> Result<()> {
        let mut occupied = BTreeSet::new();
        for (index, piece) in definition.pieces.iter().enumerate() {
            ensure!(piece.containers.len() <= 8, "too many anchors");
            let mut ids = BTreeSet::new();
            for anchor in &piece.containers {
                self.loot.check(anchor)?;
                ensure!(ids.insert(&anchor.id), "duplicate anchor ID");
                let [x, y, z] = anchor.at;
                ensure!(
                    (-32..=32).contains(&x) && (-32..=32).contains(&z) && (1..=24).contains(&y),
                    "anchor outside template"
                );
                let [sx, sz] = piece.site_position([x, z]);
                let position = [sx, y, sz];
                ensure!(
                    definition.on_flat_ground([sx, sz]) && occupied.insert(position),
                    "overlapping or out of bounds anchor"
                );
                self.validate_anchor_fills(definition, index, position)?;
            }
        }
        Ok(())
    }

    fn validate_anchor_fills(
        &self,
        definition: &Definition,
        owner: usize,
        [sx, y, sz]: [i32; 3],
    ) -> Result<()> {
        for (index, piece) in definition.pieces.iter().enumerate() {
            let [x, z] = piece.local_position([sx, sz]);
            for choice in &piece.pool {
                let template = &self.templates[&choice.template];
                if index == owner {
                    ensure!(
                        template.supports_anchor([x, y, z]),
                        "anchor needs empty space over a floor in {}",
                        choice.template
                    );
                } else {
                    // The room replaces an earlier courtyard floor. Later pieces
                    // must leave both the anchor and its supporting floor untouched.
                    ensure!(
                        template.block([x, y, z]).is_none()
                            && (index < owner || template.block([x, y - 1, z]).is_none()),
                        "anchor intersects {}",
                        piece.id
                    );
                }
            }
        }
        Ok(())
    }

    pub(super) fn validate_town_rooms(&self) -> Result<()> {
        for usage in [
            BuildingUse::Home,
            BuildingUse::Grocer,
            BuildingUse::Clinic,
            BuildingUse::Warehouse,
        ] {
            let name = usage.template();
            let template = self.templates.get(name).context("missing town template")?;
            let half = if matches!(usage, BuildingUse::Home | BuildingUse::Clinic) {
                5
            } else {
                6
            };
            ensure!(
                template.fills.iter().all(|f| f.from[0] >= -half
                    && f.to[0] <= half
                    && f.from[2] >= -5
                    && f.to[2] <= 6
                    && f.to[1] <= 10),
                "town template exceeds lot: {name}"
            );
            let anchors = self.town_anchors(usage).context("missing town room")?;
            ensure!((1..=8).contains(&anchors.len()), "invalid town storage");
            let mut ids = BTreeSet::new();
            let mut positions = BTreeSet::new();
            for anchor in anchors {
                self.loot.check(anchor)?;
                ensure!(
                    ids.insert(&anchor.id)
                        && positions.insert(anchor.at)
                        && anchor.at[1] == 1
                        && template.supports_anchor(anchor.at),
                    "invalid town anchor in {name}"
                );
            }
        }
        Ok(())
    }
}
