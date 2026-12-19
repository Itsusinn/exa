//! One CPU worker per bridge. No engine calls or resource handles on this thread.
//! Each submission has a private reply channel. Dropping the slot revokes the
//! only route to publication, even if a replacement uses identical coordinates.
use super::{presentation, terrain_surfaces, vegetation, Mesh, Solid};
use exa_client::session::Model;
use std::{
    collections::{BTreeMap, BTreeSet, VecDeque},
    sync::{
        atomic::{AtomicBool, AtomicU64, Ordering},
        mpsc::{self, Receiver, SyncSender},
        Arc, Weak,
    },
    time::Instant,
};

type Origin = [i32; 3];
const LIMIT: usize = 2;

struct Job {
    origin: Origin,
    snapshot: Box<Model>,
    anchors_only: bool,
    queued: Instant,
    live: Weak<AtomicBool>,
    work_us: Arc<AtomicU64>,
    reply: SyncSender<Output>,
}

struct Slot {
    origin: Origin,
    equipment: u64,
    live: Arc<AtomicBool>,
    reply: Receiver<Output>,
}

pub(super) struct Output {
    pub origin: Origin,
    pub anchors_only: bool,
    pub solid: Solid,
    pub water: Mesh,
    pub anchors: vegetation::Anchors,
    air: Option<presentation::AirSection>,
    pub queue_us: i64,
    pub work_us: i64,
    pub finished: Instant,
}

fn build(job: &Job) -> Output {
    let start = Instant::now();
    let air = presentation::AirSection::from_snapshot(&job.snapshot, job.origin);
    let (solid, water, anchors) = if air.is_some() {
        Default::default()
    } else {
        let (faces, water, anchors, tags) = terrain_surfaces(&job.snapshot, job.origin);
        if job.anchors_only {
            (Solid::default(), Mesh::default(), anchors)
        } else {
            (Solid::new(&faces, &tags), water, anchors)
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
enum Worker {
    #[default]
    Dormant,
    Running(SyncSender<Job>),
    Failed(String),
}

#[derive(Default)]
pub(crate) struct Near {
    generation: u64,
    worker: Worker,
    slots: VecDeque<Slot>,
    pending: BTreeSet<Origin>,
    air: BTreeMap<Origin, presentation::AirSection>,
    work_us: Arc<AtomicU64>,
    pub discarded: u64,
    pub reused: u64,
    pub submitted: u64,
}

impl Near {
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

    pub fn invalidate(&mut self, model: &Model) {
        let before = self.slots.len();
        self.slots.retain(|slot| {
            slot.equipment == model.equipment_geometry_revision
                && !model.dirty_chunks.contains(&slot.origin)
                && model.terrain.blocks.contains_key(&slot.origin)
        });
        self.discarded += (before - self.slots.len()) as u64;
    }

    pub fn dirty(&mut self, model: &Model, origin: Origin) -> bool {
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

    fn start() -> std::io::Result<SyncSender<Job>> {
        let (tx, rx) = mpsc::sync_channel::<Job>(LIMIT);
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
                    self.worker = Worker::Failed("Terrain worker disconnected".into());
                    break;
                }
            }
        }
    }

    pub(super) fn take(&mut self, model: &Model, generation: u64) -> Option<Output> {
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
                self.worker = Worker::Failed("Terrain worker stopped unexpectedly".into());
                None
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use exa_protocol::{ServerMessage, AIR, STONE, WATER};
    use std::time::Duration;

    const HERE: Origin = [-16, 0, -16];

    fn change(model: &mut Model, origin: Origin, block: u8) {
        let mut blocks = vec![AIR; 4096];
        blocks[256 + 15 * 16 + 15] = block;
        model.apply(ServerMessage::Chunk3d { origin, blocks });
    }

    fn poll_dirty(near: &mut Near, model: &mut Model) {
        near.invalidate(model);
        for key in std::mem::take(&mut model.dirty_chunks) {
            near.dirty(model, key);
        }
    }

    fn complete(near: &mut Near, model: &Model) {
        let start = Instant::now();
        loop {
            near.schedule(model, [-8., 8., -8.], std::iter::empty());
            assert!(near.error().is_none());
            if near.ready() > 0 && near.ready() == near.outstanding() {
                break;
            }
            assert!(start.elapsed() < Duration::from_secs(5));
            std::thread::sleep(Duration::from_millis(1));
        }
    }

    #[test]
    fn failed_worker_can_restart_only_after_generation_change() {
        let mut near = Near {
            generation: 1,
            worker: Worker::Failed("stopped".into()),
            ..Default::default()
        };
        near.reset(1);
        assert_eq!(near.error(), Some("stopped"));
        near.reset(2);
        assert!(matches!(near.worker, Worker::Dormant));
        let mut model = Model::default();
        let origin = [0, 0, 0];
        change(&mut model, origin, AIR);
        near.dirty(&model, origin);
        near.schedule(&model, [0.0; 3], std::iter::empty());
        assert!(matches!(near.worker, Worker::Running(_)));
        complete(&mut near, &model);
    }

    #[test]
    fn completed_work_is_revoked_by_halo_unload_equipment_and_world_change() {
        let mut model = Model::default();
        let mut near = Near::default();
        change(&mut model, HERE, STONE);
        poll_dirty(&mut near, &mut model);
        complete(&mut near, &model);
        change(&mut model, [0, 0, 0], STONE);
        assert!(model.dirty_chunks.contains(&HERE));
        poll_dirty(&mut near, &mut model);
        assert!(near.take(&model, 0).is_none());
        complete(&mut near, &model);
        assert_eq!(near.outstanding(), 2);
        model.equipment_geometry_revision += 1;
        assert!(near.take(&model, 0).is_none());
        assert_eq!((near.pending(), near.discarded), (2, 3));
        complete(&mut near, &model);
        model.apply(ServerMessage::UnloadColumn { column: [-1, -1] });
        change(&mut model, HERE, WATER);
        poll_dirty(&mut near, &mut model);
        assert!(near.take(&model, 0).is_none());
        complete(&mut near, &model);
        let fresh = near.take(&model, 0).unwrap();
        assert_eq!(fresh.origin, HERE);
        assert!(fresh.solid.vertices.is_empty());
        assert_eq!(fresh.water.vertices.len(), 36);
        assert!(near.take(&model, 1).is_none());
        assert_eq!((near.pending(), near.outstanding(), near.air()), (0, 0, 0));
    }

    #[test]
    fn empty_results_are_real_handoffs_and_only_unchanged_air_reuses_them() {
        let mut model = Model::default();
        let mut near = Near::default();
        change(&mut model, HERE, AIR);
        poll_dirty(&mut near, &mut model);
        complete(&mut near, &model);
        let air = near.take(&model, 0).unwrap();
        assert!(air.solid.vertices.is_empty() && !air.anchors_only);
        assert!(!near.dirty(&model, HERE));
        assert_eq!((near.pending(), near.reused), (0, 1));
        change(&mut model, HERE, STONE);
        poll_dirty(&mut near, &mut model);
        complete(&mut near, &model);
        assert_eq!(near.take(&model, 0).unwrap().solid.vertices.len(), 6);
        assert_eq!(near.air(), 0);
    }

    #[test]
    fn repeated_requests_are_coalesced_and_nearest_results_stay_bounded() {
        let mut model = Model::default();
        let mut near = Near::default();
        for x in -3..=3 {
            for z in -3..=3 {
                for y in 0..8 {
                    change(&mut model, [x * 16, y * 16, z * 16], AIR);
                }
            }
        }
        poll_dirty(&mut near, &mut model);
        for _ in 0..10 {
            near.dirty(&model, HERE);
            near.schedule(&model, [-8., 8., -8.], [HERE].into_iter());
        }
        assert_eq!(
            (near.pending(), near.submitted, near.outstanding()),
            (392, 2, 2)
        );
        complete(&mut near, &model);
        assert_eq!(near.take(&model, 0).unwrap().origin, HERE);
        assert_eq!(near.pending(), 391);
        near.reset(1);
        near.schedule(&model, [0.; 3], [HERE, HERE].into_iter());
        assert_eq!(near.outstanding(), 1);
        complete(&mut near, &model);
        assert!(near.take(&model, 1).unwrap().anchors_only);
    }
}
