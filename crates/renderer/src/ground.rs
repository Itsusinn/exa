//! Cache the current region per Host. Read only published worlds and use renderer animation time.
use exa_client_runtime::render::{Source, View};
use exa_protocol::{frontier::ground::INLINE_LIMIT, GroundItem3d, RemainsView};
use std::sync::atomic::{AtomicU64, Ordering};

mod batches;
mod pickup;
#[cfg(test)]
mod tests;
#[cfg(all(test, feature = "gpu"))]
pub(crate) use tests::fixture;

use batches::Groups;
pub use batches::{Batch, Patch};
pub use pickup::{Candidate, MAX_CANDIDATES};

/// One row per ID. Item origin excludes spin, model centre and bobbing offsets.
#[repr(C)]
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Instance {
    pub position: [f32; 3],
    pub id: u32,
}

impl From<&GroundItem3d> for Instance {
    fn from(row: &GroundItem3d) -> Self {
        Self {
            position: row.position,
            id: row.id,
        }
    }
}

// Frame, ground stamp and player ID can all recur in another session.
fn serial() -> u64 {
    static NEXT: AtomicU64 = AtomicU64::new(1);
    NEXT.fetch_add(1, Ordering::Relaxed)
}

/// Save after both resource sets install. Discard on device loss.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Revision {
    drops: u64,
    bags: u64,
}

#[derive(Debug, PartialEq)]
pub enum Drops<'a> {
    Keep,
    /// Clear old individual and batched resources before installing the possibly empty projection.
    Replace,
    /// Apply adjacent batch versions only, in order.
    Patch(&'a [Patch]),
}

pub struct Changes<'a> {
    pub drops: Drops<'a>,
    pub replace_remains: bool,
}

/// Count only this ground projection. Compare remains separately and skip reclassification on deletion.
#[derive(Default, Debug, PartialEq, Eq)]
pub struct Work {
    pub compared: usize,
    pub built: usize,
    pub removed: usize,
}

enum Layout {
    Singles(Vec<(String, Instance)>),
    Batched {
        groups: Groups,
        delta: Option<(u64, Vec<Patch>)>,
    },
}

impl Default for Layout {
    fn default() -> Self {
        Self::Singles(Vec::new())
    }
}

#[derive(Default)]
pub struct Ground {
    source: Option<Source>,
    epoch: u64,
    changed: Option<u64>,
    layout: Layout,
    remains: Vec<RemainsView>,
    drops: u64,
    bags: u64,
}

impl Ground {
    /// Call after every tick including world exit. Track publication separately from GPU upload.
    pub fn update(&mut self, frame: &View<'_>) -> Work {
        let Some(ground) = &frame.ground else {
            if self.source.is_some() {
                *self = Self {
                    drops: serial(),
                    bags: serial(),
                    ..Self::default()
                };
            }
            return Work::default();
        };
        let source = ground.source;
        let changed = ground.changed;
        let reset = self.source != Some(source);
        if reset {
            self.epoch = serial();
            self.source = Some(source);
        }
        let bags = ground.remains;
        if reset || bags != self.remains {
            self.remains = bags.to_vec();
            self.bags = serial();
        }
        if !reset && changed.is_some() && changed == self.changed {
            return Work::default();
        }
        self.changed = changed;
        let rows = ground.items;
        let mut work = Work::default();
        match &mut self.layout {
            Layout::Batched { groups, delta }
                if !reset && changed.is_some() && groups.can_patch(rows.len()) =>
            {
                let mut patches = delta.take().map(|(_, p)| p).unwrap_or_default();
                patches.clear();
                work.compared = groups.remove_missing(rows, &mut patches);
                work.removed = patches.len();
                *delta = Some((self.drops, patches));
            }
            _ if rows.len() > INLINE_LIMIT => {
                // Release the old index before allocating another full publication.
                self.layout = Layout::default();
                work.built = rows.len();
                self.layout = Layout::Batched {
                    groups: Groups::build(ground),
                    delta: None,
                };
            }
            // Roaming has no ground stamp. Compare each item even when counts match.
            Layout::Singles(old)
                if !reset
                    && changed.is_none()
                    && rows.len() == old.len()
                    && rows.iter().zip(old.iter()).all(|(row, (key, item))| {
                        work.compared += 1;
                        row.id == item.id
                            && row.position.map(f32::to_bits) == item.position.map(f32::to_bits)
                            && ground.kind(&row.item_id) == key
                    }) =>
            {
                return work
            }
            _ => {
                let mut singles = match std::mem::take(&mut self.layout) {
                    Layout::Singles(items) => items,
                    Layout::Batched { .. } => Vec::new(),
                };
                work.built = rows.len();
                singles.clear();
                singles.extend(
                    rows.iter()
                        .map(|row| (ground.kind(&row.item_id).to_owned(), Instance::from(row))),
                );
                self.layout = Layout::Singles(singles);
            }
        }
        self.drops = serial();
        work
    }

    /// A published world may have empty ground regardless of which version the GPU holds.
    pub fn published(&self) -> bool {
        self.source.is_some()
    }

    /// Continue animations within one source. Invalidate on player, generation or connection change.
    #[cfg(feature = "gpu")]
    pub(crate) fn epoch(&self) -> u64 {
        self.epoch
    }

    pub fn revision(&self) -> Revision {
        Revision {
            drops: self.drops,
            bags: self.bags,
        }
    }

    /// Pass None on first use, device loss or partial write failure. Rebuild after skipped removals.
    pub fn changes_since(&self, uploaded: Option<Revision>) -> Changes<'_> {
        Changes {
            drops: match (uploaded, &self.layout) {
                (Some(r), _) if r.drops == self.drops => Drops::Keep,
                (
                    Some(r),
                    Layout::Batched {
                        delta: Some((prev, patches)),
                        ..
                    },
                ) if r.drops == *prev => Drops::Patch(patches),
                _ => Drops::Replace,
            },
            replace_remains: uploaded.is_none_or(|r| r.bags != self.bags),
        }
    }

    pub fn len(&self) -> usize {
        match &self.layout {
            Layout::Singles(items) => items.len(),
            Layout::Batched { groups, .. } => groups.len(),
        }
    }

    pub fn is_empty(&self) -> bool {
        self.len() == 0
    }

    /// Individual and batch modes are exclusive. Use ordered for authoritative order.
    pub fn singles(&self) -> &[(String, Instance)] {
        match &self.layout {
            Layout::Singles(items) => items,
            Layout::Batched { .. } => &[],
        }
    }

    fn groups(&self) -> Option<&Groups> {
        match &self.layout {
            Layout::Singles(_) => None,
            Layout::Batched { groups, .. } => Some(groups),
        }
    }

    pub fn batches(&self) -> impl Iterator<Item = &Batch> {
        self.groups().into_iter().flat_map(Groups::batches)
    }

    pub fn remains(&self) -> &[RemainsView] {
        &self.remains
    }

    pub fn get(&self, id: u32) -> Option<(&str, Instance)> {
        match &self.layout {
            Layout::Singles(items) => items.iter().find(|(_, v)| v.id == id).map(single),
            Layout::Batched { groups, .. } => groups.get(id),
        }
    }

    pub fn ordered(&self) -> impl Iterator<Item = (&str, Instance)> {
        self.singles()
            .iter()
            .map(single)
            .chain(self.groups().into_iter().flat_map(Groups::ordered))
    }
}

fn single((key, instance): &(String, Instance)) -> (&str, Instance) {
    (key, *instance)
}
