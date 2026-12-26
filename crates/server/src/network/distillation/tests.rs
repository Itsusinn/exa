use super::{session::reply, Delivery, DesignService, Session, Slot};
use exa_industry_fixtures::design_result;
use exa_protocol::{
    DistillationCommand::{self, Calculate, Cancel},
    DistillationResult, DistillationSpec, DistillationStatus,
};
use std::sync::{
    atomic::{AtomicBool, Ordering},
    Arc,
};
use tokio::{
    sync::oneshot,
    task::{AbortHandle, JoinHandle},
};

/* Exercise the native boundary of the verified transition.
 * Origin Rust: <none; new executable code>
 */
#[test]
fn delivery_rejects_wrong_owner_superseded_terminal_and_revoked_jobs() {
    let running = reply(7, DistillationStatus::Running, "");
    let newer = reply(8, DistillationStatus::Running, "");
    let terminal = reply(7, DistillationStatus::Cancelled, "");
    let start = || Delivery::Running {
        player: 9,
        request: 7,
        cancelled: (),
    };
    let result = || Err("worker error".to_string());
    for latest in [
        None,
        Some((10, &running)),
        Some((9, &newer)),
        Some((9, &terminal)),
    ] {
        assert!(start().finish(latest, result()).is_none());
    }
    let mut cancelled = start();
    cancelled.cancel(Some((9, Some(7))), |_| {});
    assert!(cancelled.finish(Some((9, &running)), result()).is_none());
    assert_eq!(
        start().finish(Some((9, &running)), result()),
        Some((9, 7, result()))
    );
}

fn calculate(request_id: u64) -> DistillationCommand {
    Calculate {
        request_id,
        spec: DistillationSpec::default(),
    }
}

fn invalid(request_id: u64) -> DistillationCommand {
    Calculate {
        request_id,
        spec: DistillationSpec {
            trays: 13,
            ..Default::default()
        },
    }
}

struct Pending {
    cancelled: Arc<AtomicBool>,
    release: oneshot::Sender<Result<DistillationResult, String>>,
    worker: AbortHandle,
}

impl Pending {
    async fn finish(self, outcome: Result<DistillationResult, String>) {
        self.release.send(outcome).unwrap();
        while !self.worker.is_finished() {
            tokio::task::yield_now().await;
        }
    }
}

// Hold the blocking task until the test chooses its result and completion order.
fn running() -> (DesignService, Pending) {
    let (release, wait) = oneshot::channel();
    let worker = tokio::task::spawn_blocking(move || wait.blocking_recv().unwrap());
    let cancelled = Arc::new(AtomicBool::new(false));
    let pending = Pending {
        cancelled: cancelled.clone(),
        release,
        worker: worker.abort_handle(),
    };
    (with_job(worker, cancelled), pending)
}

fn with_job(
    worker: JoinHandle<Result<DistillationResult, String>>,
    cancelled: Arc<AtomicBool>,
) -> DesignService {
    let mut service = DesignService::default();
    service.register(9);
    service.sessions.get_mut(&9).unwrap().latest =
        Some(reply(7, DistillationStatus::Running, "running"));
    service.slot = Slot::with_worker(
        Delivery::Running {
            player: 9,
            request: 7,
            cancelled,
        },
        worker,
    );
    service
}

#[tokio::test]
async fn cancelled_worker_keeps_its_slot_until_return_and_shutdown_joins_it() {
    let (mut service, pending) = running();
    service.slot.cancel_for(9, Some(2));
    service.unregister(10);
    assert!(!pending.cancelled.load(Ordering::Relaxed));
    service.unregister(9);
    assert!(matches!(
        service.slot.delivery(),
        Some(Delivery::Cancelling)
    ));
    assert!(pending.cancelled.load(Ordering::Relaxed));
    assert!(service.poll().await.is_none());
    assert!(
        service.slot.delivery().is_some(),
        "cancel cannot free a still-running blocking slot"
    );
    pending.finish(Err("test worker finished".into())).await;
    service.shutdown().await;
    assert!(service.slot.delivery().is_none());
}

#[tokio::test]
async fn shutdown_signals_a_running_worker_and_waits_for_its_return() {
    let (mut service, pending) = running();
    {
        let shutdown = service.shutdown();
        tokio::pin!(shutdown);
        tokio::select! {
            biased;
            () = &mut shutdown => panic!("shutdown returned before the worker"),
            () = std::future::ready(()) => {}
        }
        assert!(pending.cancelled.load(Ordering::Relaxed));
        pending.release.send(Err("stopped".into())).unwrap();
        shutdown.await;
        assert!(pending.worker.is_finished());
    }
    assert!(service.sessions.is_empty());
    assert!(service.slot.delivery().is_none());
    assert!(service.poll().await.is_none());
}

#[test]
fn invalid_ids_and_unknown_players_are_ignored_and_stale_requests_do_not_replace_replies() {
    let mut service = DesignService::default();
    assert_eq!(service.command(9, calculate(1)), None);
    service.register(9);
    let max = i64::MAX as u64;
    for id in [0, max + 1, u64::MAX] {
        assert_eq!(service.command(9, calculate(id)), None);
        assert_eq!(service.command(9, Cancel { request_id: id }), None);
    }
    let rejected = service.command(9, invalid(max)).unwrap();
    assert_eq!(
        rejected,
        reply(
            max,
            DistillationStatus::Rejected,
            "参数超出二元蒸馏设计器范围。"
        )
    );
    let stale = service.command(9, invalid(1)).unwrap();
    assert_eq!(
        stale,
        reply(1, DistillationStatus::Rejected, "设计请求已过期。")
    );
    assert_eq!(service.command(9, calculate(max)).unwrap(), rejected);
    assert_eq!(
        service.command(9, Cancel { request_id: max }).unwrap(),
        rejected
    );
}

#[tokio::test]
async fn cancellation_replays_and_competitors_cannot_steal_the_slot_before_poll() {
    let (mut service, pending) = running();
    service.register(10);
    for (player, request_id) in [(9, 6), (9, 8), (10, 7)] {
        let answer = service.command(player, Cancel { request_id }).unwrap();
        assert_eq!(
            answer,
            reply(
                request_id,
                DistillationStatus::Rejected,
                "取消请求已过期或不存在。"
            )
        );
    }
    assert_eq!(
        service.command(9, invalid(7)).unwrap().status,
        DistillationStatus::Running
    );
    let busy = service.command(10, calculate(7)).unwrap();
    assert_eq!(
        busy,
        reply(
            7,
            DistillationStatus::Rejected,
            "设计计算器忙，请稍后重新计算。"
        )
    );
    assert!(!pending.cancelled.load(Ordering::Relaxed));

    let cancel = Cancel { request_id: 7 };
    let cancelled = service.command(9, cancel.clone()).unwrap();
    assert_eq!(
        cancelled,
        reply(7, DistillationStatus::Cancelled, "计算已取消。")
    );
    assert!(pending.cancelled.load(Ordering::Relaxed));
    assert_eq!(service.command(9, cancel).unwrap(), cancelled);
    assert_eq!(
        service.command(10, calculate(8)).unwrap().message,
        busy.message
    );
    pending.finish(Err("too late".into())).await;
    assert_eq!(
        service.command(10, calculate(9)).unwrap().message,
        busy.message
    );
    assert_eq!(service.poll().await, None);
    assert_eq!(service.command(9, calculate(7)).unwrap(), cancelled);
    assert_eq!(
        service.command(10, calculate(9)).unwrap().message,
        busy.message
    );
    assert_eq!(
        service.command(10, calculate(10)).unwrap().status,
        DistillationStatus::Running
    );
    service.shutdown().await;
}

#[tokio::test]
async fn replacement_revokes_before_validation_and_keeps_its_rejection() {
    for (command, message) in [
        (invalid(8), "参数超出二元蒸馏设计器范围。"),
        (calculate(8), "设计计算器忙，请稍后重新计算。"),
    ] {
        let (mut service, pending) = running();
        let answer = service.command(9, command).unwrap();
        assert_eq!(answer, reply(8, DistillationStatus::Rejected, message));
        assert!(pending.cancelled.load(Ordering::Relaxed));
        pending.finish(Err("superseded".into())).await;
        assert_eq!(service.poll().await, None);
        assert_eq!(service.command(9, calculate(8)).unwrap(), answer);
    }
}

#[tokio::test]
async fn completed_but_unpolled_worker_cannot_publish_to_reused_player_and_request() {
    let (mut service, pending) = running();
    pending.finish(Err("old connection".into())).await;
    service.unregister(9);
    assert_eq!(service.command(9, calculate(7)), None);
    service.register(9);
    let busy = service.command(9, calculate(7)).unwrap();
    assert_eq!(busy.status, DistillationStatus::Rejected);
    assert_eq!(service.poll().await, None);
    assert_eq!(service.command(9, calculate(7)).unwrap(), busy);
    assert_eq!(service.poll().await, None);
}

#[tokio::test]
async fn late_completion_cannot_fill_the_replacement_session_cache() {
    for logout in [false, true] {
        let (mut service, pending) = running();
        if logout {
            service.unregister(9);
        }
        service.register(9);
        pending.finish(Ok(design_result())).await;
        assert_eq!(service.poll().await, None);
        assert_eq!(
            service.command(9, calculate(7)).unwrap().status,
            DistillationStatus::Running
        );
        service.shutdown().await;
    }
}

#[tokio::test]
async fn aborted_task_returns_one_failure_and_releases_the_slot() {
    let worker = tokio::spawn(std::future::pending());
    worker.abort();
    while !worker.is_finished() {
        tokio::task::yield_now().await;
    }
    let mut service = with_job(worker, Arc::new(AtomicBool::new(false)));
    let failed = reply(7, DistillationStatus::Failed, "设计后台任务失败。");
    assert_eq!(service.poll().await, Some((9, failed.clone())));
    assert_eq!(service.poll().await, None);
    assert_eq!(service.command(9, calculate(7)), Some(failed));
    assert!(service.slot.delivery().is_none());
}

#[tokio::test]
async fn failed_worker_publishes_once_and_replays_a_bounded_utf8_message() {
    let (mut service, pending) = running();
    let prefix = "x".repeat(511);
    pending.finish(Err(format!("{prefix}€"))).await;
    let (owner, failed) = service.poll().await.unwrap();
    assert_eq!(owner, 9);
    assert_eq!(failed, reply(7, DistillationStatus::Failed, &prefix));
    assert!(failed.valid());
    assert_eq!(service.poll().await, None);
    assert_eq!(service.command(9, invalid(7)).unwrap(), failed);
    assert_eq!(
        service.command(9, Cancel { request_id: 7 }).unwrap(),
        failed
    );
}

#[tokio::test]
async fn only_valid_results_are_published_and_completed_replies_are_stable() {
    let (mut service, pending) = running();
    pending.finish(Ok(design_result())).await;
    let (owner, completed) = service.poll().await.unwrap();
    assert_eq!(owner, 9);
    assert_eq!(completed.status, DistillationStatus::Completed);
    assert_eq!(completed.result, Some(design_result()));
    assert!(completed.valid());
    assert_eq!(service.poll().await, None);
    assert_eq!(service.command(9, invalid(7)).unwrap(), completed);
    assert_eq!(
        service.command(9, Cancel { request_id: 7 }).unwrap(),
        completed
    );

    let mut invalid = design_result();
    invalid.stages.pop();
    let mut session = Session::default();
    let failed = session.complete(8, Ok(invalid));
    assert_eq!(
        failed,
        reply(
            8,
            DistillationStatus::Failed,
            "计算结果超出允许范围，未发布。"
        )
    );
    assert!(failed.valid());
}
