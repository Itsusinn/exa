//! Bounded CPU-only distant meshing. No engine objects cross the worker boundary.
use exa_client_core::{distant::Tile, voxel::Client3d};
use exa_protocol::*;
use std::sync::{
    atomic::{AtomicU64, Ordering},
    mpsc, Arc,
};

pub const MAX_FINE_VERTICES: usize = 24_576;
pub const MAX_COARSE_VERTICES: usize = 4_096;

mod geometry;
#[cfg(test)]
mod r10;
mod slot;
#[cfg(test)]
mod tests;
mod worker;
use slot::MeshSlot;
pub use slot::{Key, ReadyMesh};
#[cfg(test)]
use worker::build;
use worker::{Channels, Job};

impl Key {
    fn current(self, model: &Client3d, generation: u64) -> bool {
        self.live(generation, resident(model, self.tile))
    }
}

fn desired_tile(model: &Client3d, tile: DistantTileKey) -> Option<(&DistantTileKey, &Tile)> {
    if !model.distant.desired.contains(&tile) {
        return None;
    }
    model.distant.tiles.get_key_value(&tile)
}

fn resident(model: &Client3d, tile: DistantTileKey) -> slot::Resident {
    desired_tile(model, tile).map(|(&tile, data)| (tile, data.revision, data.mesh_revision))
}

#[derive(Default)]
pub struct Mesher {
    channels: Option<Channels>,
    cancellation: Arc<AtomicU64>,
    slot: MeshSlot,
    preferred: Option<Key>,
    fallback: Vec<DistantTileKey>,
    pub discarded: u64,
}

impl Mesher {
    pub fn reset(&mut self) {
        self.cancellation.fetch_add(1, Ordering::Relaxed);
        if self.error().is_some() {
            self.channels = None;
        }
        // Wait for the old worker's acknowledgement even if the next session reuses every key.
        self.slot.reset();
        self.preferred = None;
        self.fallback.clear();
    }

    /// Oldest visible handoffs first. Hints never add work, change residency,
    /// preempt the ready slot or override a full-cache coarsening request.
    pub fn set_fallback_columns(&mut self, origins: impl Iterator<Item = [i32; 2]>) {
        self.fallback.clear();
        self.fallback.extend(
            origins
                .take(96)
                .map(|origin| DistantTileKey { origin, stride: 1 }),
        );
    }

    pub fn error(&self) -> Option<&str> {
        match &self.slot {
            MeshSlot::Failed(message) => Some(message),
            _ => None,
        }
    }

    pub fn pump(&mut self, model: &mut Client3d, generation: u64) {
        self.invalidate(model, generation);
        self.poll(model, generation);
        if !model.ready || !matches!(self.slot, MeshSlot::Idle) {
            return;
        }
        if let Some(job) = self.next_job(model, generation) {
            self.submit(job);
        }
    }

    fn invalidate(&mut self, model: &Client3d, generation: u64) {
        if self.preferred.is_some_and(|key| {
            !key.current(model, generation) || !model.distant.dirty.contains(&key.tile)
        }) {
            self.preferred = None;
        }
        match &self.slot {
            MeshSlot::Ready(result) if !result.key.current(model, generation) => {
                self.slot.reset();
                self.discarded += 1;
            }
            MeshSlot::Building(key) if !key.current(model, generation) => {
                self.cancellation.fetch_add(1, Ordering::Relaxed);
                self.slot.reset();
            }
            _ => {}
        }
    }

    fn poll(&mut self, model: &Client3d, generation: u64) {
        let Some(channels) = &self.channels else {
            return;
        };
        let result = match channels.rx.try_recv() {
            Ok(result) => result,
            Err(mpsc::TryRecvError::Empty) => return,
            Err(mpsc::TryRecvError::Disconnected) => {
                self.worker_stopped();
                return;
            }
        };
        // Only the outstanding job owns a reply. An unsolicited message must
        // never displace a ready mesh or clear a worker failure.
        let facts = result
            .as_ref()
            .and_then(|done| resident(model, done.key.tile));
        if self.in_flight() && self.slot.receive(result, generation, facts) {
            self.preferred = None;
        } else {
            self.discarded += 1;
        }
    }

    fn pending_job(&self, model: &Client3d, generation: u64, tile: DistantTileKey) -> Option<Job> {
        if !model.distant.dirty.contains(&tile) {
            return None;
        }
        let (&tile, data) = desired_tile(model, tile)?;
        Some(Job {
            key: Key {
                generation,
                epoch: model.distant.epoch,
                tile,
                revision: data.revision,
                mesh_revision: data.mesh_revision,
            },
            serial: self.cancellation.load(Ordering::Relaxed),
            blocks: data.blocks.clone(),
        })
    }

    fn next_job(&self, model: &mut Client3d, generation: u64) -> Option<Job> {
        let priorities = self
            .preferred
            .iter()
            .map(|key| key.tile)
            .chain(self.fallback.iter().copied());
        for tile in priorities {
            if let Some(job) = self.pending_job(model, generation, tile) {
                return Some(job);
            }
        }
        let center = model.distant.center;
        let &tile = model.distant.dirty.iter().min_by_key(|c| {
            let key = **c;
            let dx = i64::from(key.origin[0] + key.span() / 2 - (center[0] * 16 + 8));
            let dz = i64::from(key.origin[1] + key.span() / 2 - (center[1] * 16 + 8));
            // The plan also has fine leaves outside the square guard.
            // A corner at (4,4) must precede a closer fringe at (5,0).
            let guard =
                key.stride == 1 && dx.abs().max(dz.abs()) <= i64::from(FAR_FINE_RADIUS * 16);
            (
                key.stride != 1,
                key.stride == 1
                    && model
                        .terrain
                        .has_column([key.origin[0] / 16, key.origin[1] / 16]),
                !guard,
                dx * dx + dz * dz,
                key,
            )
        })?;
        let job = self.pending_job(model, generation, tile);
        if job.is_none() {
            // DistantCache normally prunes dirty entries on eviction and plan changes.
            model.distant.dirty.remove(&tile);
        }
        job
    }

    fn submit(&mut self, job: Job) {
        let channels = match &self.channels {
            Some(channels) => channels,
            None => match Channels::start(self.cancellation.clone()) {
                Ok(channels) => self.channels.insert(channels),
                Err(error) => {
                    self.slot =
                        MeshSlot::Failed(format!("Distant mesher could not start: {error}"));
                    return;
                }
            },
        };
        let key = job.key;
        match channels.tx.try_send(job) {
            Ok(()) => self.slot = MeshSlot::Building(key),
            Err(mpsc::TrySendError::Full(_)) => {}
            Err(mpsc::TrySendError::Disconnected(_)) => self.worker_stopped(),
        }
    }

    fn worker_stopped(&mut self) {
        self.slot = MeshSlot::Failed("Distant mesher stopped unexpectedly".into());
    }

    pub fn take(&mut self, model: &mut Client3d, generation: u64) -> Option<ReadyMesh> {
        let key = self.peek_key(model, generation)?;
        // The verified handoff rechecks residency and retags only the view epoch.
        let result = self
            .slot
            .take(generation, resident(model, key.tile), model.distant.epoch)?;
        model.distant.dirty.remove(&result.key.tile);
        Some(result)
    }

    pub fn peek_key(&mut self, model: &mut Client3d, generation: u64) -> Option<Key> {
        self.pump(model, generation);
        match &self.slot {
            MeshSlot::Ready(result) => Some(result.key),
            _ => None,
        }
    }

    /// Let a completed fine mesh yield to a coarse replacement that can free GPU
    /// space. This never consumes the yielded tile's dirty work or adds a result slot.
    pub fn prioritize(
        &mut self,
        model: &mut Client3d,
        generation: u64,
        tile: DistantTileKey,
    ) -> bool {
        let Some(ready) = self.peek_key(model, generation) else {
            return false;
        };
        if !model.ready || ready.tile == tile {
            return false;
        }
        let Some(job) = self.pending_job(model, generation, tile) else {
            return false;
        };
        // Keep the request until the worker returns a matching mesh, including
        // retries after a full channel or a rejected reply.
        self.preferred = Some(job.key);
        model.distant.dirty.insert(ready.tile);
        self.slot.reset();
        self.submit(job);
        self.error().is_none()
    }

    pub fn in_flight(&self) -> bool {
        matches!(self.slot, MeshSlot::Building(_) | MeshSlot::Cancelling)
    }
    pub fn ready(&self) -> bool {
        matches!(self.slot, MeshSlot::Ready(_))
    }
}

impl Drop for Mesher {
    fn drop(&mut self) {
        self.cancellation.fetch_add(1, Ordering::Relaxed);
        // Dropping both channels wakes an idle receiver or a blocked result sender.
        // No join or disk work on the presentation thread.
    }
}
