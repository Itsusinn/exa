//! One CPU worker per host. No engine calls or resource handles on this thread.
//! Each submission has a private reply channel. Dropping the slot revokes the
//! only route to publication, even if a replacement uses identical coordinates.
use super::{terrain_surfaces, Anchors, Origin, SolidFaces};
use crate::{mesh::Mesh, presentation, session::Model};
use std::{
    collections::{BTreeMap, BTreeSet, VecDeque},
    sync::{
        atomic::{AtomicBool, AtomicU64, Ordering},
        mpsc::{self, Receiver, SyncSender},
        Arc, Weak,
    },
    time::Instant,
};

const LIMIT: usize = 2;

struct Job<S> {
    origin: Origin,
    snapshot: Box<Model>,
    anchors_only: bool,
    queued: Instant,
    live: Weak<AtomicBool>,
    work_us: Arc<AtomicU64>,
    reply: SyncSender<Output<S>>,
}

struct Slot<S> {
    origin: Origin,
    equipment: u64,
    live: Arc<AtomicBool>,
    reply: Receiver<Output<S>>,
}

pub struct Output<S = SolidFaces> {
    pub origin: Origin,
    /// If true, replace only vegetation. Empty solid and water buffers do not clear terrain.
    pub anchors_only: bool,
    pub solid: S,
    pub water: Mesh,
    pub anchors: Anchors,
    air: Option<presentation::AirSection>,
    pub queue_us: i64,
    pub work_us: i64,
    pub finished: Instant,
}

fn build<S: From<SolidFaces> + Default>(job: &Job<S>) -> Output<S> {
    let start = Instant::now();
    let air = presentation::AirSection::from_snapshot(&job.snapshot, job.origin);
    let (solid, water, anchors) = if air.is_some() {
        Default::default()
    } else {
        let (faces, water, anchors) = terrain_surfaces(&job.snapshot, job.origin);
        if job.anchors_only {
            (S::default(), Mesh::default(), anchors)
        } else {
            (S::from(faces), water, anchors)
        }
    };
    let finished = Instant::now();
    Output {
        origin: job.origin,
        anchors_only: job.anchors_only,
        solid,
        water,
        anchors,
        air,
        queue_us: start.duration_since(job.queued).as_micros() as i64,
        work_us: finished.duration_since(start).as_micros() as i64,
        finished,
    }
}

#[derive(Default)]
enum Worker<S> {
    #[default]
    Dormant,
    Running(SyncSender<Job<S>>),
    Failed(String),
}

/// One worker thread per host. Queued, running and completed work share two active slots.
/// Deliver [SolidFaces] by default. Hosts can use `From<SolidFaces>` to prepare their vertex layout
/// in the background. Conversion must operate on data alone without accessing graphics resources.
#[derive(Default)]
pub struct Near<S = SolidFaces> {
    generation: u64,
    worker: Worker<S>,
    slots: VecDeque<Slot<S>>,
    pending: BTreeSet<Origin>,
    air: BTreeMap<Origin, presentation::AirSection>,
    work_us: Arc<AtomicU64>,
    pub discarded: u64,
    pub reused: u64,
    pub submitted: u64,
}

impl<S: From<SolidFaces> + Default + Send + 'static> Near<S> {
    pub fn reset(&mut self, generation: u64) {
        if self.generation != generation {
            // Retain the worker, not the old world's results or pending keys.
            *self = Self {
                generation,
                worker: match std::mem::take(&mut self.worker) {
                    Worker::Failed(_) => Worker::Dormant,
                    other => other,
                },
                ..Self::default()
            };
        }
    }

    /// Invalidate results against the full dirty set before consuming notifications. Return unloaded coordinates
    /// so the host can clear stale meshes. Skip only unchanged air sections already handed off.
    pub fn take_dirty(&mut self, model: &mut Model, generation: u64) -> BTreeSet<Origin> {
        self.reset(generation);
        self.invalidate(model);
        let mut dirty = std::mem::take(&mut model.dirty_chunks);
        dirty.retain(|&origin| self.dirty(model, origin));
        dirty
    }

    fn invalidate(&mut self, model: &Model) {
        let before = self.slots.len();
        self.slots.retain(|slot| {
            slot.equipment == model.equipment_geometry_revision
                && !model.dirty_chunks.contains(&slot.origin)
                && model.terrain.blocks.contains_key(&slot.origin)
        });
        self.discarded += (before - self.slots.len()) as u64;
    }

    fn dirty(&mut self, model: &Model, origin: Origin) -> bool {
        if self
            .air
            .get(&origin)
            .is_some_and(|section| section.unchanged(model, origin))
        {
            self.reused += 1;
            return false;
        }
        self.air.remove(&origin);
        if model.terrain.blocks.contains_key(&origin) {
            self.pending.insert(origin);
        } else {
            self.pending.remove(&origin);
        }
        true
    }

    pub fn error(&self) -> Option<&str> {
        match &self.worker {
            Worker::Failed(message) => Some(message),
            _ => None,
        }
    }

    fn start() -> std::io::Result<SyncSender<Job<S>>> {
        let (tx, rx) = mpsc::sync_channel::<Job<S>>(LIMIT);
        std::thread::Builder::new()
            .name("near-mesh".into())
            .spawn(move || {
                while let Ok(job) = rx.recv() {
                    if job.live.strong_count() != 0 {
                        let output = build(&job);
                        job.work_us
                            .fetch_add(output.work_us as u64, Ordering::Relaxed);
                        if job.reply.try_send(output).is_ok() {
                            if let Some(live) = job.live.upgrade() {
                                live.store(true, Ordering::Release);
                            }
                        }
                    }
                }
            })?;
        Ok(tx)
    }

    pub fn outstanding(&self) -> usize {
        self.slots.len()
    }
    // Include CPU spent on cancelled results, with a new counter per world.
    pub fn work_us(&self) -> u64 {
        self.work_us.load(Ordering::Relaxed)
    }

    pub fn ready(&self) -> usize {
        self.slots
            .iter()
            .filter(|slot| slot.live.load(Ordering::Acquire))
            .count()
    }

    pub fn pending(&self) -> usize {
        self.pending.len()
    }
    pub fn air(&self) -> usize {
        self.air.len()
    }

    /// Schedule full sections by distance to the player, then refresh device occlusion in host order.
    /// Keep refresh requests until receiving anchors or a full section, or until unload.
    pub fn schedule(
        &mut self,
        model: &Model,
        feet: [f32; 3],
        mut refresh: impl Iterator<Item = Origin>,
    ) {
        if self.error().is_some() {
            return;
        }
        while self.slots.len() < LIMIT {
            let available = |p: &Origin| !self.slots.iter().any(|s| s.origin == *p);
            let closest = self
                .pending
                .iter()
                .copied()
                .filter(available)
                .min_by(|a, b| {
                    let distance = |[x, y, z]: Origin| {
                        let dx = x as f32 + 8. - feet[0];
                        let dy = y as f32 + 8. - feet[1];
                        let dz = z as f32 + 8. - feet[2];
                        dx * dx + dy * dy + dz * dz
                    };
                    distance(*a).total_cmp(&distance(*b))
                });
            let anchors_only = closest.is_none();
            let Some(origin) = closest
                .or_else(|| refresh.find(|p| available(p) && model.terrain.blocks.contains_key(p)))
            else {
                break;
            };
            if matches!(self.worker, Worker::Dormant) {
                self.worker = match Self::start() {
                    Ok(tx) => Worker::Running(tx),
                    Err(e) => Worker::Failed(format!("Cannot start terrain worker: {e}")),
                };
            }
            let Worker::Running(tx) = &self.worker else {
                break;
            };
            let (reply, rx) = mpsc::sync_channel(1);
            let live = Arc::new(AtomicBool::new(false));
            let job = Job {
                origin,
                anchors_only,
                snapshot: presentation::terrain_snapshot(model, origin),
                queued: Instant::now(),
                live: Arc::downgrade(&live),
                work_us: self.work_us.clone(),
                reply,
            };
            match tx.try_send(job) {
                Ok(()) => {
                    self.slots.push_back(Slot {
                        origin,
                        equipment: model.equipment_geometry_revision,
                        live,
                        reply: rx,
                    });
                    self.submitted += 1;
                }
                Err(mpsc::TrySendError::Full(_)) => break,
                Err(mpsc::TrySendError::Disconnected(_)) => {
                    self.fail("Terrain worker disconnected");
                    break;
                }
            }
        }
    }

    fn fail(&mut self, message: &str) {
        self.worker = Worker::Failed(message.into());
        self.discarded += self.slots.len() as u64;
        self.slots.clear();
    }

    /// Take one valid result without blocking. The host must accept each returned result.
    pub fn take(&mut self, model: &Model, generation: u64) -> Option<Output<S>> {
        self.reset(generation);
        self.invalidate(model);
        let slot = self.slots.front()?;
        match slot.reply.try_recv() {
            Ok(mut output) => {
                self.slots.pop_front();
                if !output.anchors_only {
                    self.pending.remove(&output.origin);
                    if let Some(section) = output.air.take() {
                        self.air.insert(output.origin, section);
                    }
                }
                Some(output)
            }
            Err(mpsc::TryRecvError::Empty) => None,
            Err(mpsc::TryRecvError::Disconnected) => {
                self.fail("Terrain worker stopped unexpectedly");
                None
            }
        }
    }
}

#[cfg(test)]
mod tests;
