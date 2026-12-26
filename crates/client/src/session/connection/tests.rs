use super::*;
use std::{
    cell::{Cell, RefCell},
    collections::VecDeque,
    rc::Rc,
};
use tokio::sync::{mpsc, oneshot};

#[derive(Default)]
struct Wire {
    events: RefCell<VecDeque<NetworkEvent>>,
    closed: Cell<bool>,
    finished: Cell<bool>,
}

impl Transport for Rc<Wire> {
    fn send(&self, _: ClientMessage) -> Result<(), String> {
        assert!(!self.closed.get());
        Ok(())
    }

    fn poll(&mut self) -> Option<NetworkEvent> {
        assert!(!self.closed.get(), "polled retired transport");
        self.events.borrow_mut().pop_front()
    }

    fn close(&mut self) {
        assert!(!self.closed.replace(true), "closed twice");
    }

    fn finished(&self) -> bool {
        self.finished.get()
    }
}

impl Wire {
    fn login(&self, session: &mut Session) {
        self.events.borrow_mut().extend(
            fixture::login()
                .into_iter()
                .chain(fixture::chunks([0, 0], 3))
                .chain([ServerMessage::World3d(Box::new(fixture::frame(
                    1,
                    fixture::snapshot(1),
                )))])
                .map(NetworkEvent::Message),
        );
        session.tick();
        assert!(session.model.ready && session.connected());
    }

    fn disconnect(&self, reason: &str) {
        self.events
            .borrow_mut()
            .push_back(NetworkEvent::Disconnected(reason.into()));
    }
}

fn starting() -> (Session, mpsc::Sender<LocalEvent>, oneshot::Receiver<()>) {
    let (tx, events) = mpsc::channel(2);
    let (shutdown, stop) = oneshot::channel();
    let session = Session {
        connection: Connection::Starting(LocalServer::new(events, shutdown)),
        ..Default::default()
    };
    (session, tx, stop)
}

fn ready() -> LocalEvent {
    LocalEvent::Ready("127.0.0.1:9000".parse().unwrap(), vec![42])
}

fn join(session: &mut Session, tx: &mpsc::Sender<LocalEvent>) -> Rc<Wire> {
    let wire = Rc::new(Wire::default());
    tx.try_send(ready()).unwrap();
    let update = session
        .connection
        .poll_local(&mut session.retired_transports, |address, cert| {
            assert_eq!(address.port(), 9000);
            assert_eq!(cert, [42]);
            Ok(wire.clone())
        });
    assert!(update.is_none());
    wire.login(session);
    assert!(session.local_running() && !session.shutdown_pending());
    wire
}

#[test]
fn cancelled_start_ignores_ready_and_blocks_every_destination_until_finished() {
    let (mut session, tx, mut stop) = starting();
    session.disconnect();
    stop.try_recv().unwrap();
    let generation = session.generation;
    session.disconnect();
    session.start_singleplayer("unused.bin".into());
    session.address = "invalid".into();
    session.connect();
    session.load_demo();
    tx.try_send(ready()).unwrap();
    tx.try_send(LocalEvent::Finished(Ok(()))).unwrap();
    assert!(session
        .connection
        .poll_local::<Rc<Wire>>(&mut session.retired_transports, |_, _| panic!(
            "connected after cancellation"
        ),)
        .is_none());
    assert!(session.local_running() && session.shutdown_pending());
    assert!(!session.demo() && !session.connected() && !session.local_error);
    assert_eq!(session.generation, generation);
    assert_eq!(session.status, "正在保存并关闭单人世界…");
    session.tick();
    assert!(!session.local_running() && !session.shutdown_pending());
    assert_eq!(session.status, "单人世界已保存并关闭");
    session.load_demo();
    assert!(session.demo() && session.model.ready);
}

#[test]
fn failed_local_connection_requests_shutdown_and_rejects_another_ready() {
    let (mut session, tx, mut stop) = starting();
    tx.try_send(ready()).unwrap();
    let status = session
        .connection
        .poll_local::<Rc<Wire>>(&mut session.retired_transports, |_, _| {
            anyhow::bail!("network unavailable")
        });
    assert_eq!(
        status,
        Some(Err("本地连接失败：network unavailable".into()))
    );
    stop.try_recv().unwrap();
    assert!(session.local_running() && session.shutdown_pending() && !session.connected());
    tx.try_send(ready()).unwrap();
    assert!(session
        .connection
        .poll_local::<Rc<Wire>>(&mut session.retired_transports, |_, _| panic!(
            "retried a failed local connection"
        ),)
        .is_none());
    drop(tx);
    session.tick();
    assert!(session.local_error && !session.shutdown_pending() && !session.local_running());
}

#[test]
fn switching_from_local_waits_for_save_but_not_the_closed_loopback_transport() {
    let (mut session, tx, mut stop) = starting();
    let wire = join(&mut session, &tx);
    session.connect_remote::<Rc<Wire>>(|_| panic!("started a remote world before saving"));
    stop.try_recv().unwrap();
    assert!(wire.closed.get() && session.local_running() && session.shutdown_pending());
    assert!(!session.connected() && !session.model.ready);
    session.disconnect();
    tx.try_send(LocalEvent::Finished(Ok(()))).unwrap();
    session.tick();
    assert!(!session.local_running() && session.shutdown_pending() && !session.local_error);
    assert_eq!(session.status, "单人世界已保存并关闭");
    let remote = Rc::new(Wire::default());
    session.connect_remote(|_| Ok(remote.clone()));
    remote.login(&mut session);
    assert!(session.shutdown_pending());
    wire.finished.set(true);
    session.tick();
    assert!(session.model.ready && session.connected() && !session.shutdown_pending());
}

#[test]
fn authority_failure_before_network_disconnect_retires_feed_and_clears_world() {
    let (mut session, tx, _) = starting();
    let wire = join(&mut session, &tx);
    let generation = session.generation;
    wire.disconnect("late network error");
    tx.try_send(LocalEvent::Finished(Err(anyhow::anyhow!("save failed"))))
        .unwrap();
    session.tick();
    assert!(session.local_error && !session.local_running() && !session.connected());
    assert!(wire.closed.get() && session.shutdown_pending());
    assert!(session.generation > generation && !session.model.ready);
    assert!(session.connection.request_ids().is_none() && session.frontier_source().is_none());
    assert_eq!(wire.events.borrow().len(), 1);
    assert_eq!(session.status, "单人世界错误：save failed");
    session.disconnect();
    wire.finished.set(true);
    session.tick();
    assert!(!session.shutdown_pending());
    assert_eq!(session.status, "单人世界错误：save failed");
}

#[test]
fn transport_failure_survives_repeated_close_and_successful_save_but_save_error_wins() {
    for save_failed in [false, true] {
        let (mut session, tx, mut stop) = starting();
        let wire = join(&mut session, &tx);
        wire.disconnect("lost connection");
        session.tick();
        stop.try_recv().unwrap();
        assert!(session.local_error && wire.closed.get() && !session.connected());
        wire.finished.set(true);
        session.disconnect();
        session.load_demo();
        session.tick();
        assert!(session.local_running() && session.shutdown_pending() && !session.demo());
        assert_eq!(session.status, "lost connection");
        let result = if save_failed {
            Err(anyhow::anyhow!("disk full"))
        } else {
            Ok(())
        };
        tx.try_send(LocalEvent::Finished(result)).unwrap();
        session.tick();
        assert!(!session.local_running() && !session.shutdown_pending() && session.local_error);
        assert_eq!(
            session.status,
            if save_failed {
                "单人世界错误：disk full"
            } else {
                "lost connection"
            }
        );
    }
}

#[test]
fn launch_failure_never_enters_saving_or_blocks_retry() {
    let mut session = Session::with_launcher(|_, mode| {
        assert_eq!(mode, GameMode::Sandbox);
        anyhow::bail!("worker unavailable")
    });
    session.start_singleplayer("unused.bin".into());
    assert!(session.local_error && !session.local_running() && !session.shutdown_pending());
    assert_eq!(session.status, "单人游戏启动失败：worker unavailable");
    session.connect_remote(|_| Ok(Rc::new(Wire::default())));
    assert!(session.connected() && !session.local_error);
}

#[test]
fn local_worker_exit_without_finished_releases_start_and_reports_failure() {
    let mut session = Session::with_launcher(|_, mode| {
        assert_eq!(mode, GameMode::Survival);
        let (_, events) = mpsc::channel(1);
        let (shutdown, _) = oneshot::channel();
        Ok(LocalServer::new(events, shutdown))
    });
    session.start_singleplayer_mode("unused.bin".into(), GameMode::Survival);
    assert!(session.local_running() && !session.shutdown_pending());
    assert_eq!(session.status, "正在启动单人世界…");
    session.tick();
    assert!(session.local_error && !session.local_running() && !session.shutdown_pending());
    assert_eq!(
        session.status,
        "单人世界错误：local server worker stopped unexpectedly"
    );
    session.address = "invalid".into();
    session.connect();
    assert!(!session.local_error && !session.connected());
    assert!(session.status.starts_with("Connection failed: "));
}

#[test]
fn remote_reconnect_is_independent_of_retired_workers_and_late_events() {
    let mut session = Session::default();
    let old = Rc::new(Wire::default());
    session.connect_remote(|_| Ok(old.clone()));
    old.login(&mut session);
    let (_, ids) = session.connection.request_sender().unwrap();
    ids.needs.observe(1);
    ids.craft.observe(2);
    ids.unit.observe(3);
    ids.utility.observe(4);
    ids.assembly.observe(5);
    ids.distillation.observe(6);
    ids.pipe.observe(7);
    old.login(&mut session);
    let previous = session.frontier_source().unwrap();
    assert_eq!(request_ids(&session), [1, 2, 3, 4, 5, 6, 7]);
    let fresh = Rc::new(Wire::default());
    session.connect_remote(|_| Ok(fresh.clone()));
    assert!(old.closed.get() && session.connected() && session.shutdown_pending());
    assert_eq!(session.status, "Connecting...");
    assert!(!session.model.ready && session.frontier_source().is_none());
    old.disconnect("late disconnect");
    fresh.login(&mut session);
    let current = session.frontier_source().unwrap();
    assert_ne!(current, previous);
    assert_eq!(request_ids(&session), [0; 7]);
    assert!(session.shutdown_pending());
    old.finished.set(true);
    session.tick();
    assert_eq!(old.events.borrow().len(), 1);
    assert_eq!(session.frontier_source(), Some(current));
    assert_eq!(session.status, "Connected / 3D world");
    assert!(session.connected() && session.model.ready && !session.shutdown_pending());
    session.disconnect();
    session.disconnect();
    assert!(fresh.closed.get() && session.shutdown_pending() && !session.local_running());
    fresh.finished.set(true);
    session.tick();
    assert!(!session.shutdown_pending() && !session.local_error && !session.connected());
    assert_eq!(session.status, "Disconnected");
}

fn request_ids(session: &Session) -> [u64; 7] {
    let ids = session.connection.request_ids().unwrap();
    [
        ids.needs.last(),
        ids.craft.last(),
        ids.unit.last(),
        ids.utility.last(),
        ids.assembly.last(),
        ids.distillation.last(),
        ids.pipe.last(),
    ]
}

#[test]
fn safe_spawn_errors_are_localized_only_in_the_session() {
    let error = anyhow::anyhow!("spawn failed")
        .context(crate::local_server::NoSpawnLand)
        .context("Cannot generate terrain");
    assert!(format!("{error:#}").is_ascii() && format!("{error:?}").is_ascii());
    assert!(
        local_world_message(&error)
            == "单人世界错误：出生区域没有足够的安全陆地，请使用其他世界种子。",
        "Missing localized spawn advice"
    );
    let other = anyhow::anyhow!("missing checkpoint");
    assert!(
        local_world_message(&other) == "单人世界错误：missing checkpoint",
        "Other errors must retain their details"
    );
}

#[test]
fn remote_session_needs_no_launcher_for_demo_or_shutdown() {
    let mut session = Session::default();
    session.start_singleplayer("unused.bin".into());
    assert!(session.local_error && !session.local_running());
    assert_eq!(session.status, "当前客户端未配置单人服务。");
    session.load_demo();
    assert!(session.demo() && session.model.ready && !session.connected());
    assert_eq!(
        session.model.item_registry.as_ref().unwrap().iter().len(),
        63
    );
    session.disconnect();
    assert!(!session.shutdown_pending() && !session.demo());
}
