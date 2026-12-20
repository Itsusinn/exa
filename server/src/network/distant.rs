//! Background preview work can replenish its own slots between simulation
//! ticks. The authority still owns source selection, cache updates and sending.
use crate::voxel::{distant, VoxelWorld};
use std::{
    collections::HashMap,
    sync::{
        atomic::{AtomicBool, Ordering},
        Arc,
    },
    time::{Duration, Instant},
};
use tokio::task::{Id, JoinSet};

#[cfg(test)]
mod r10;

const WORKERS: usize = 2;
// Soft cap on authority time for preview selection and result application per
// tick. An individual batch is indivisible. Worker CPU time is separate.
const AUTHORITY_BUDGET: Duration = Duration::from_millis(4);

#[derive(Default)]
pub(super) struct Service {
    #[cfg(test)]
    trace: Option<r10::Trace>,
    jobs: JoinSet<Vec<distant::Output>>,
    columns: HashMap<Id, Vec<[i32; 2]>>,
    cancelled: Arc<AtomicBool>,
    remaining: Duration,
    patches: usize,
}

impl Drop for Service {
    fn drop(&mut self) {
        self.cancelled.store(true, Ordering::Relaxed);
    }
}

impl Service {
    pub(super) fn tick(&mut self, world: &mut VoxelWorld) {
        // Only this entry point is allowed to send, retaining per-player
        // live-queue reservations, view ordering and byte/message limits.
        #[cfg(test)]
        let start = self.trace.as_ref().map(|_| Instant::now());
        world.stream_distant();
        #[cfg(test)]
        if let (Some(trace), Some(start)) = (&mut self.trace, start) {
            trace.stream_ns = start.elapsed().as_nanos() as u64;
        }
        self.remaining = AUTHORITY_BUDGET;
        self.patches = distant::CACHE_PATCHES;
        self.refill(world);
    }

    fn refill(&mut self, world: &mut VoxelWorld) {
        while self.jobs.len() < WORKERS && !self.remaining.is_zero() {
            let start = Instant::now();
            let reserved = self.columns.values().flatten().copied().collect();
            let inputs = world.distant_batch(reserved, &mut self.patches);
            #[cfg(test)]
            if let Some(trace) = &mut self.trace {
                trace.selected(start, inputs.len(), self.patches);
            }
            if inputs.is_empty() {
                self.remaining = self.remaining.saturating_sub(start.elapsed());
                break;
            }
            let columns = inputs.iter().map(|input| input.column).collect();
            let cancelled = self.cancelled.clone();
            #[cfg(test)]
            let inputs = r10::stamp(inputs, self.trace.is_some());
            let task = self
                .jobs
                .spawn_blocking(move || distant::build_batch(inputs, &cancelled));
            self.columns.insert(task.id(), columns);
            self.remaining = self.remaining.saturating_sub(start.elapsed());
        }
    }

    pub(super) fn running(&self) -> bool {
        !self.jobs.is_empty()
    }

    /// The join is cancellation-safe in select!. Keep the reservation until
    /// the task is reaped, even if a worker fails or returns a partial batch.
    pub(super) async fn next(&mut self) -> Option<Vec<distant::Output>> {
        let (id, outputs) = match self.jobs.join_next_with_id().await? {
            Ok(result) => result,
            Err(error) => {
                tracing::warn!(%error, "distant worker failed");
                (error.id(), vec![])
            }
        };
        if self
            .columns
            .remove(&id)
            .is_some_and(|cols| cols.len() != outputs.len())
        {
            // Apply successful columns, but wait for the next tick to retry
            // missing ones, including when a worker failed completely.
            self.remaining = Duration::ZERO;
        }
        Some(outputs)
    }

    pub(super) fn complete(&mut self, world: &mut VoxelWorld, outputs: Vec<distant::Output>) {
        if outputs.is_empty() {
            return;
        }
        let start = Instant::now();
        world.apply_distant(outputs);
        #[cfg(test)]
        if let Some(trace) = &mut self.trace {
            trace.apply_ns = start.elapsed().as_nanos() as u64;
        }
        self.remaining = self.remaining.saturating_sub(start.elapsed());
        self.refill(world);
    }

    pub(super) async fn shutdown(&mut self) {
        self.cancelled.store(true, Ordering::Relaxed);
        self.jobs.shutdown().await;
        self.columns.clear();
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use exa_protocol::ServerMessage;
    use std::collections::BTreeSet;
    use tokio::sync::mpsc;

    #[tokio::test]
    async fn failed_and_partial_batches_release_slots_and_defer_retries() {
        let mut world = VoxelWorld::new(12345).unwrap();
        let (tx, _rx) = mpsc::channel(64);
        world.register_player(1, tx).unwrap();
        let (tx, _far) = mpsc::channel(distant::FAR_QUEUE_CAPACITY);
        world.attach_distant_sender(1, tx).unwrap();
        world.stream_distant();
        let mut service = Service::default();
        for fail in [true, false] {
            service.remaining = Duration::MAX;
            service.patches = distant::CACHE_PATCHES;
            let mut inputs = world.distant_batch(BTreeSet::new(), &mut service.patches);
            assert_eq!(inputs.len(), distant::BATCH_COLUMNS);
            let columns: Vec<_> = inputs.iter().map(|input| input.column).collect();
            let missing = inputs.pop().unwrap().column;
            let task = service.jobs.spawn_blocking(move || {
                assert!(!fail, "simulated worker failure");
                distant::build_batch(inputs, &AtomicBool::new(false))
            });
            service.columns.insert(task.id(), columns.clone());
            let outputs = service.next().await.unwrap();
            assert_eq!(outputs.len(), if fail { 0 } else { columns.len() - 1 });
            service.complete(&mut world, outputs);
            assert!(service.columns.is_empty() && !service.running());
            assert_eq!(service.remaining, Duration::ZERO);
            let retry = world.distant_batch(BTreeSet::new(), &mut service.patches);
            assert!(retry.iter().any(|i| i.column == missing));
            assert_eq!(retry.iter().any(|i| i.column == columns[0]), fail);
        }
    }

    /// Isolate the preview scheduler: a stationary observer, a drained far
    /// queue, real generation and cache admission, no QUIC or rendering.
    #[tokio::test]
    #[ignore = "wall-clock cold preview throughput sample"]
    async fn cold_preview_256_columns() {
        let mut world = VoxelWorld::new(12345).unwrap();
        let before = world.terrain.clone();
        let (tx, _rx) = mpsc::channel(64);
        world.register_player(1, tx).unwrap();
        let (tx, mut far) = mpsc::channel(distant::FAR_QUEUE_CAPACITY);
        world.attach_distant_sender(1, tx).unwrap();
        let mut service = Service::default();
        let mut ticks = 0;
        let mut batches = 0;
        assert_eq!(world.cold_preview_count(), 0);
        let started = Instant::now();
        let mut clock = tokio::time::interval(Duration::from_secs_f32(exa_simulation::DT));
        clock.set_missed_tick_behavior(tokio::time::MissedTickBehavior::Skip);
        let count = loop {
            tokio::select! {
                _ = clock.tick() => {
                    ticks += 1;
                    service.tick(&mut world);
                    assert!(service.running() || !far.is_empty(), "preview stalled");
                    while far.try_recv().is_ok() {}
                }
                Some(outputs) = service.next(), if service.running() => {
                    assert!(!outputs.is_empty());
                    service.complete(&mut world, outputs);
                    batches += 1;
                    let cold = world.cold_preview_count();
                    if cold >= 256 {
                        break cold;
                    }
                }
            }
        };
        let elapsed = started.elapsed().as_secs_f64();
        eprintln!(
            "cold previews: {count} columns, {ticks} ticks, {batches} batches, {elapsed:.3}s, {:.1} columns/s",
            count as f64 / elapsed
        );
        service.shutdown().await;
        assert_eq!(world.terrain, before);
    }

    #[tokio::test]
    async fn completions_refill_without_player_ticks_or_extra_sends() {
        let mut world = VoxelWorld::new(12345).unwrap();
        let before = world.terrain.clone();
        let (tx, _rx) = mpsc::channel(64);
        world.register_player(1, tx).unwrap();
        let (tx, mut far) = mpsc::channel(distant::FAR_QUEUE_CAPACITY);
        world.attach_distant_sender(1, tx).unwrap();
        let mut service = Service::default();
        service.tick(&mut world);
        assert!(matches!(
            far.try_recv(),
            Ok(ServerMessage::DistantView { .. })
        ));
        // Exercise the completion path independently of machine speed.
        service.remaining = Duration::MAX;
        service.refill(&mut world);
        let mut requested = BTreeSet::new();
        for _ in 0..4 {
            assert_eq!(service.jobs.len(), WORKERS);
            let active: BTreeSet<_> = service.columns.values().flatten().copied().collect();
            assert_eq!(active.len(), WORKERS * distant::BATCH_COLUMNS);
            requested.extend(active);
            let outputs = service.next().await.unwrap();
            assert_eq!(outputs.len(), distant::BATCH_COLUMNS);
            service.complete(&mut world, outputs);
        }
        assert_eq!(requested.len(), (WORKERS + 3) * distant::BATCH_COLUMNS);
        assert!(far.is_empty());
        assert_eq!(world.terrain, before);
        service.remaining = Duration::ZERO;
        while let Some(outputs) = service.next().await {
            service.complete(&mut world, outputs);
        }
        assert!(!service.running());
        assert!(service.columns.is_empty());
        service.tick(&mut world);
        assert!(matches!(
            far.try_recv(),
            Ok(ServerMessage::DistantTile { .. })
        ));
        service.remaining = Duration::MAX;
        service.refill(&mut world);
        assert!(service.running());
        service.shutdown().await;
        assert!(service.cancelled.load(Ordering::Relaxed));
        assert!(service.columns.is_empty() && !service.running());
    }
}
