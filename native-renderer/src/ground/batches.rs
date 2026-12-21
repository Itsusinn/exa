use super::{kind, GroundItem3d, Instance, Model, INLINE_LIMIT};
use exa_protocol::frontier::ground::MAX_REMOVED;
use std::collections::{BTreeMap, HashMap};

pub struct Batch {
    pub kind: String,
    pub instances: Vec<Instance>,
}

/// Apply in order. Write any moved row at index before truncating to len and retire empty batches immediately.
#[derive(Debug, PartialEq)]
pub struct Patch {
    pub kind: String,
    pub index: usize,
    pub write: Option<Instance>,
    pub len: usize,
}

#[derive(Default)]
pub(super) struct Groups {
    order: Vec<u32>,
    slots: HashMap<u32, (usize, usize)>,
    // Allocate by first appearance. Release empty batches but retain IDs to avoid renumbering other batches.
    batches: Vec<Batch>,
}

impl Groups {
    pub fn build(m: &Model, rows: &[GroundItem3d]) -> Self {
        let mut groups = Self {
            order: Vec::with_capacity(rows.len()),
            slots: HashMap::with_capacity(rows.len()),
            batches: Vec::new(),
        };
        let mut keys = BTreeMap::new();
        for run in rows.chunk_by(|a, b| a.item_id == b.item_id) {
            let key = kind(m, &run[0].item_id);
            let batch = *keys.entry(key).or_insert_with(|| {
                groups.batches.push(Batch {
                    kind: key.to_owned(),
                    instances: Vec::new(),
                });
                groups.batches.len() - 1
            });
            let data = &mut groups.batches[batch].instances;
            data.reserve(run.len());
            for row in run {
                groups.order.push(row.id);
                groups.slots.insert(row.id, (batch, data.len()));
                data.push(row.into());
            }
        }
        groups
    }

    pub fn len(&self) -> usize {
        self.order.len()
    }

    pub fn is_empty(&self) -> bool {
        self.order.is_empty()
    }

    pub fn batches(&self) -> impl Iterator<Item = &Batch> {
        self.batches.iter().filter(|b| !b.instances.is_empty())
    }

    pub fn get(&self, id: u32) -> Option<(&str, Instance)> {
        let &(batch, index) = self.slots.get(&id)?;
        let b = &self.batches[batch];
        Some((&b.kind, b.instances[index]))
    }

    pub fn ordered(&self) -> impl Iterator<Item = (&str, Instance)> {
        self.order.iter().map(|&id| self.get(id).unwrap())
    }

    pub fn can_patch(&self, count: usize) -> bool {
        count > INLINE_LIMIT && (1..=MAX_REMOVED).contains(&self.len().saturating_sub(count))
    }

    // Protocol 37 only allows ordered deletion within a source. Consumers may skip ticks.
    // Compare IDs in one pass without reading survivor names or catalogue entries. Swap only within batch storage.
    pub fn remove_missing(&mut self, rows: &[GroundItem3d], patches: &mut Vec<Patch>) {
        let mut next = 0;
        self.order.retain(|&id| {
            if rows.get(next).is_some_and(|row| row.id == id) {
                next += 1;
                return true;
            }
            let (batch, index) = self.slots.remove(&id).unwrap();
            let b = &mut self.batches[batch];
            let data = &mut b.instances;
            data.swap_remove(index);
            let write = data.get(index).copied();
            if let Some(moved) = write {
                self.slots.get_mut(&moved.id).unwrap().1 = index;
            }
            patches.push(Patch {
                kind: b.kind.clone(),
                index,
                write,
                len: data.len(),
            });
            if data.is_empty() {
                *data = Vec::new();
            }
            false
        });
        debug_assert_eq!(next, rows.len());
    }
}
