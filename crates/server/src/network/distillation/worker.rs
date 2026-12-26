//! The blocking job owns the slot through cancellation and until it is joined.
use super::Delivery;
use exa_protocol::{DistillationResult, DistillationSpec};
use std::sync::{
    atomic::{AtomicBool, Ordering},
    Arc,
};
use tokio::task::JoinHandle;

type Outcome = Result<DistillationResult, String>;

#[derive(Default)]
pub(super) struct Slot {
    job: Option<Job>,
}

struct Job {
    delivery: Delivery<Arc<AtomicBool>>,
    worker: JoinHandle<Outcome>,
}

impl Job {
    /* Keep the store before revocation.
     * Origin Rust: fn cancel(&mut self) {
     *         if let Delivery::Running { cancelled, .. } = &self.delivery {
     *             cancelled.store(true, Ordering::Relaxed);
     *             self.delivery = Delivery::Cancelling;
     *         }
     *     }
     */
    fn cancel(&mut self, target: Option<(u32, Option<u64>)>) {
        self.delivery
            .cancel(target, |token| token.store(true, Ordering::Relaxed));
    }
}

impl Slot {
    pub(super) fn try_start(&mut self, player: u32, request: u64, spec: DistillationSpec) -> bool {
        if self.job.is_some() {
            return false;
        }
        let cancelled = Arc::new(AtomicBool::new(false));
        let cancel = cancelled.clone();
        let worker = tokio::task::spawn_blocking(move || {
            std::panic::catch_unwind(|| crate::distillation::solve(&spec, &cancel))
                .unwrap_or_else(|_| Err("设计计算异常，未发布任何结果。".into()))
        });
        self.job = Some(Job {
            delivery: Delivery::Running {
                player,
                request,
                cancelled,
            },
            worker,
        });
        true
    }

    pub(super) fn cancel_for(&mut self, player: u32, request: Option<u64>) {
        if let Some(job) = &mut self.job {
            /* Check the exact target in the delivery transition.
             * Origin Rust: if matches!(job.delivery, Delivery::Running {player: owner, request: id, ..}
             *                 if owner == player && request.is_none_or(|wanted| id == wanted))
             *             {
             *                 job.cancel();
             *             }
             */
            job.cancel(Some((player, request)));
        }
    }

    pub(super) async fn poll(&mut self) -> Option<(Delivery<Arc<AtomicBool>>, Outcome)> {
        if !self.job.as_ref()?.worker.is_finished() {
            return None;
        }
        let job = self.job.take()?;
        let result = job
            .worker
            .await
            .unwrap_or_else(|_| Err("设计后台任务失败。".into()));
        Some((job.delivery, result))
    }

    pub(super) async fn shutdown(&mut self) {
        if let Some(mut job) = self.job.take() {
            /* Shutdown revokes every target.
             * Origin Rust: job.cancel();
             */
            job.cancel(None);
            let _ = job.worker.await;
        }
    }
}

#[cfg(test)]
impl Slot {
    pub(super) fn with_worker(
        delivery: Delivery<Arc<AtomicBool>>,
        worker: JoinHandle<Outcome>,
    ) -> Self {
        Self {
            job: Some(Job { delivery, worker }),
        }
    }

    pub(super) fn delivery(&self) -> Option<&Delivery<Arc<AtomicBool>>> {
        self.job.as_ref().map(|job| &job.delivery)
    }
}
