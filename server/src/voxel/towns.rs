//! World-local town starts. The migration boundary is immutable for the
//! lifetime of the save. Runtime exploration only adds validated layouts.
use super::{ecology, structures};
use crate::voxel::town_layout::*;
use anyhow::{ensure, Result};
use serde::{Deserialize, Serialize};
use std::{
    collections::{BTreeMap, BTreeSet},
    sync::{Arc, RwLock},
};

type Column = [i32; 2];
type Start = ([i32; 2], Arc<TownLayout>);
const RULES: u32 = 1;

// This index contains facts, unlike the planner's bounded positive/negative
// cache. No preview or checkpoint holds a lock while generating or doing IO.
pub(in crate::voxel) struct Towns {
    planner: TownPlanner,
    frozen: Arc<BTreeSet<Column>>,
    started: RwLock<BTreeMap<[i32; 2], Arc<TownLayout>>>,
}

#[derive(Serialize, Deserialize)]
pub(in crate::voxel) struct Archive {
    rules: u32,
    templates: u64,
    frozen: Vec<Column>,
    boundary: u64,
    starts: Vec<([i32; 2], TownLayout)>,
}

pub(in crate::voxel) struct Snapshot {
    frozen: Arc<BTreeSet<Column>>,
    starts: Vec<Start>,
}

fn boundary(seed: u64, columns: &[Column]) -> u64 {
    columns
        .iter()
        .fold(seed, |h, &[x, z]| ecology::hash(h, x, 25, z))
}

impl Snapshot {
    // Materialize the large arrays on the checkpoint writer.
    pub(in crate::voxel) fn archive(self, seed: u64) -> Archive {
        let frozen: Vec<_> = self.frozen.iter().copied().collect();
        Archive {
            rules: RULES,
            templates: structures::revision(),
            boundary: boundary(seed, &frozen),
            frozen,
            starts: self
                .starts
                .into_iter()
                .map(|(r, t)| (r, Arc::unwrap_or_clone(t)))
                .collect(),
        }
    }
}

impl Towns {
    pub(in crate::voxel) fn new(seed: u64, columns: BTreeSet<Column>) -> Result<Arc<Self>> {
        let frozen = Arc::new(columns);
        Ok(Arc::new(Self {
            planner: planner(seed, frozen.clone())?,
            frozen,
            started: Default::default(),
        }))
    }

    pub(in crate::voxel) fn restore(
        seed: u64,
        columns: BTreeSet<Column>,
        archive: Archive,
    ) -> Result<Arc<Self>> {
        ensure!(
            archive.rules == RULES && archive.templates == structures::revision(),
            "unsupported town rules or structure assets"
        );
        ensure!(
            archive.frozen.windows(2).all(|p| p[0] < p[1])
                && archive.frozen.iter().all(|p| columns.contains(p))
                && boundary(seed, &archive.frozen) == archive.boundary,
            "invalid pre-town exploration boundary"
        );
        let towns = Self::new(seed, archive.frozen.into_iter().collect())?;
        // Verify once per touched region against its pinned rules, including
        // missing/extra records and all coordinates before using them as indices.
        let touched: BTreeSet<_> = columns
            .into_iter()
            .filter_map(|c| towns.planner.candidate_for_column(c).map(|s| s.region))
            .collect();
        let mut saved = archive.starts.into_iter();
        for r in touched {
            if let Some(expected) = towns.planner.layout(r) {
                let Some((region, layout)) = saved.next() else {
                    anyhow::bail!("missing town start")
                };
                ensure!(region == r && layout == *expected, "invalid town start");
                towns.commit((region, Arc::new(layout)));
            }
        }
        ensure!(saved.next().is_none(), "unexpected town start");
        Ok(towns)
    }

    pub(in crate::voxel) fn snapshot(&self) -> Snapshot {
        Snapshot {
            frozen: self.frozen.clone(),
            starts: self
                .started
                .read()
                .unwrap()
                .iter()
                .map(|(&r, t)| (r, t.clone()))
                .collect(),
        }
    }

    pub(super) fn start(&self, c: Column) -> Option<Start> {
        let r = self.planner.candidate_for_column(c)?.region;
        let pinned = self.started.read().unwrap().get(&r).cloned();
        Some((r, pinned.or_else(|| self.planner.layout(r))?))
    }

    pub(super) fn commit(&self, (r, layout): Start) {
        self.started.write().unwrap().entry(r).or_insert(layout);
    }
}

fn planner(seed: u64, frozen: Arc<BTreeSet<Column>>) -> Result<TownPlanner> {
    let catalog = structures::catalog()?;
    Ok(TownPlanner::new(
        seed,
        move |site| {
            let bounds = site.bounds();
            let [min, max] = bounds.map(|p| p.map(|v| v.div_euclid(16)));
            // Entire possible spawn search area. Never use the current player position.
            if (0..2).all(|i| min[i] < 8 && max[i] >= -4) {
                return false;
            }
            !(min[0]..=max[0]).any(|x| (min[1]..=max[1]).any(|z| frozen.contains(&[x, z])))
                && !catalog.intersects(seed, bounds)
        },
        move |[x, z]| {
            let s = ecology::surface(seed, x, z);
            Some(TownSurface {
                height: s.height,
                water: s.water,
                protected: false,
            })
        },
    ))
}

#[cfg(test)]
#[path = "town_tests.rs"]
mod tests;
