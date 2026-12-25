//! Keep swap removal within each publication key even when two keys share the legacy crate.
use crate::{
    ground::{Drops, Ground, Instance, Patch, Revision},
    miniatures::{self, Model},
};
use anyhow::{ensure, Context, Result};
use std::collections::HashMap;

use super::ItemUploads;

// Coordinates precede item ID and spawn phase. Static remains use the last two words for their full u64 ID.
pub(super) type Row = [u32; 5];

pub(super) fn phase(seconds: f64) -> f32 {
    (seconds * 0.65 % std::f64::consts::TAU) as f32
}

pub(super) fn row(position: [f32; 3], id: u64) -> Row {
    let [x, y, z] = position.map(f32::to_bits);
    [x, y, z, id as u32, (id >> 32) as u32]
}

fn drop_row(i: &Instance) -> Row {
    row(i.position, i.id.into())
}

pub(super) trait Upload {
    type Buffer;
    fn create(&self, rows: &[Row]) -> Result<Self::Buffer>;
    fn write(&self, buffer: &Self::Buffer, index: usize, value: Row) -> Result<()>;
}

pub(super) struct Batch<B> {
    pub kind: String,
    pub model: &'static Model,
    pub buffer: B,
    // Build on replacement only. Check moved IDs and coordinates against the last row without rescanning survivors.
    pub rows: Vec<Row>,
}

pub(super) struct Cache<B> {
    pub drops: Vec<Batch<B>>,
    pub bags: Option<Batch<B>>,
    revision: Option<Revision>,
    v6: bool,
    singles_epoch: Option<u64>,
}

impl<B> Default for Cache<B> {
    fn default() -> Self {
        Self {
            drops: Vec::new(),
            bags: None,
            revision: None,
            v6: false,
            singles_epoch: None,
        }
    }
}

impl<B> Cache<B> {
    pub fn batches(&self) -> impl Iterator<Item = &Batch<B>> {
        self.drops.iter().chain(&self.bags)
    }

    pub fn sync(
        &mut self,
        ground: &Ground,
        v6: bool,
        seconds: f64,
        upload: &impl Upload<Buffer = B>,
    ) -> Result<ItemUploads> {
        // Discard any partial update after failure. Recover from None next time.
        let mut pending = std::mem::take(self);
        ensure!(seconds.is_finite() && seconds >= 0., "invalid item time");
        let changes = ground.changes_since(pending.revision);
        let mut stats = ItemUploads::default();
        let drops = if v6 == pending.v6 {
            changes.drops
        } else {
            Drops::Replace
        };
        match drops {
            Drops::Keep => {}
            Drops::Replace => {
                stats.released_batches = pending.drops.len();
                pending.v6 = v6;
                pending.replace(ground, seconds, upload)?;
                stats.drop_writes = ground.len();
            }
            Drops::Patch(edits) => {
                for edit in edits {
                    pending.patch(edit, upload, &mut stats)?;
                }
                // A slot can move several times. Compare the published value after the full patch set.
                let mut expected = ground.batches();
                for b in &pending.drops {
                    let src = expected.next().context("unexpected ground batch")?;
                    ensure!(src.kind == b.kind && src.instances.len() == b.rows.len());
                    ensure!(
                        miniatures::ground(&src.kind, v6).is_some_and(|m| m.key == b.model.key),
                        "batch and mesh differ"
                    );
                    for edit in edits.iter().filter(|p| p.kind == b.kind) {
                        if let Some(i) = src.instances.get(edit.index) {
                            ensure!(
                                b.rows[edit.index] == drop_row(i),
                                "swap removal result mismatch"
                            );
                        }
                    }
                }
                ensure!(expected.next().is_none(), "missing ground batch");
            }
        }
        if changes.replace_remains {
            stats.released_batches += usize::from(pending.bags.take().is_some());
            let bags = ground.remains();
            if !bags.is_empty() {
                let rows: Vec<_> = bags.iter().map(|b| row(b.position, b.id)).collect();
                pending.bags = Some(Batch {
                    kind: String::new(),
                    model: miniatures::remains(),
                    buffer: upload.create(&rows)?,
                    rows,
                });
                stats.bag_writes = bags.len();
            }
        }
        stats.drops = ground.len();
        stats.bags = ground.remains().len();
        stats.drop_batches = pending.drops.len();
        pending.revision = Some(ground.revision());
        *self = pending;
        Ok(stats)
    }

    fn replace(
        &mut self,
        ground: &Ground,
        seconds: f64,
        upload: &impl Upload<Buffer = B>,
    ) -> Result<()> {
        let epoch = (self.v6 && !ground.singles().is_empty()).then(|| ground.epoch());
        // Scan only the previous small set. Start fresh on batch exit, source change or V6 activation.
        let mut births = HashMap::new();
        if epoch.is_some() && epoch == self.singles_epoch {
            for b in &self.drops {
                for r in &b.rows {
                    births.insert((r[3], b.model.key), r[4]);
                }
            }
        }
        self.singles_epoch = epoch;
        self.drops.clear();
        let mut install = |kind: &str, rows: Vec<Row>| -> Result<()> {
            let model = miniatures::ground(kind, self.v6).context("missing ground appearance")?;
            self.drops.push(Batch {
                kind: kind.to_owned(),
                model,
                buffer: upload.create(&rows)?,
                rows,
            });
            Ok(())
        };
        for b in ground.batches() {
            install(&b.kind, b.instances.iter().map(drop_row).collect())?;
        }
        // Group small sets by first key occurrence and retain publication order within each batch.
        let mut slots = HashMap::new();
        let mut groups = Vec::<(&str, Vec<Row>)>::new();
        for (kind, i) in ground.singles() {
            let slot = *slots.entry(kind).or_insert_with(|| {
                groups.push((kind, Vec::new()));
                groups.len() - 1
            });
            let mut r = drop_row(i);
            if self.v6 {
                let model = miniatures::item(kind).context("missing individual appearance")?;
                r[4] = births
                    .get(&(i.id, model.key))
                    .copied()
                    .unwrap_or_else(|| phase(seconds).to_bits());
            }
            groups[slot].1.push(r);
        }
        for (kind, rows) in groups {
            install(kind, rows)?;
        }
        Ok(())
    }

    fn patch(
        &mut self,
        edit: &Patch,
        upload: &impl Upload<Buffer = B>,
        stats: &mut ItemUploads,
    ) -> Result<()> {
        let slot = self
            .drops
            .iter()
            .position(|b| b.kind == edit.kind)
            .context("missing swap removal batch")?;
        let batch = &mut self.drops[slot];
        ensure!(
            batch.rows.len().checked_sub(1) == Some(edit.len)
                && edit.index <= edit.len
                && edit.write.is_some() == (edit.index < edit.len),
            "invalid swap removal range"
        );
        if let Some(item) = edit.write {
            let value = drop_row(&item);
            ensure!(
                batch.rows[edit.len] == value,
                "swap removal source mismatch"
            );
            upload.write(&batch.buffer, edit.index, value)?;
            stats.drop_writes += 1;
        }
        batch.rows.swap_remove(edit.index);
        stats.removals += 1;
        if batch.rows.is_empty() {
            self.drops.remove(slot);
            stats.released_batches += 1;
        }
        Ok(())
    }
}
