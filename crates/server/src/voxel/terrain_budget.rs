//! Connection-local payload credit. Only the writer replenishes it, after
//! accepting a live snapshot. Stalled writers cannot accumulate catch-up work.
use std::sync::{
    atomic::{AtomicUsize, Ordering::Relaxed},
    Arc,
};

pub(super) const COLUMN: usize = 16 * 16 * super::WORLD_HEIGHT as usize;
const LIMIT: usize = COLUMN + 64 * 1024;

#[derive(Clone)]
pub(crate) struct TerrainBudget(Arc<AtomicUsize>);

impl Default for TerrainBudget {
    fn default() -> Self {
        Self(Arc::new(AtomicUsize::new(COLUMN)))
    }
}

impl TerrainBudget {
    // Allow terrain one third of the estimated window per RTT, spread across
    // snapshots. Leave room for live traffic, framing and retransmissions.
    pub(crate) fn on_snapshot(&self, window: u64, rtt: std::time::Duration) {
        let per_second = u128::from(window) * 1000 / rtt.as_millis().max(1);
        let per_tick = per_second / (3 * u128::from(exa_protocol::TICKS_PER_SECOND));
        self.grant(per_tick.clamp(1, LIMIT as u128) as usize);
    }

    pub(super) fn grant(&self, bytes: usize) {
        self.0
            .update(Relaxed, Relaxed, |n| n.saturating_add(bytes).min(LIMIT));
    }
    pub(super) fn available(&self) -> usize {
        self.0.load(Relaxed)
    }
    // The authority is the sole consumer. Debit only committed enqueues.
    pub(super) fn spend(&self, bytes: usize) {
        self.0.fetch_sub(bytes, Relaxed);
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::time::Duration;

    #[test]
    fn terrain_credit_tracks_the_path_and_cannot_burst_after_idle() {
        let budget = TerrainBudget::default();
        let writer = budget.clone();
        budget.spend(COLUMN);
        writer.on_snapshot(9000, Duration::from_millis(100));
        assert_eq!(budget.available(), 1000);
        writer.on_snapshot(9000, Duration::from_millis(200));
        assert_eq!(budget.available(), 1500);
        writer.on_snapshot(1, Duration::MAX);
        assert_eq!(budget.available(), 1501);
        for _ in 0..100 {
            writer.on_snapshot(u64::MAX, Duration::ZERO);
        }
        assert_eq!(budget.available(), LIMIT);
    }
}
