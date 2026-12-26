use super::*;
use tokio::time::timeout;

const DEADLINE: Duration = Duration::from_secs(5);

fn identity_path() -> PathBuf {
    PathBuf::from(env!("CARGO_MANIFEST_DIR"))
        .join("../../target/identity-tests")
        .join(uuid::Uuid::new_v4().to_string())
        .join("client.uuid")
}

async fn wait_for_exit(session: &QuicSession) {
    timeout(DEADLINE, async {
        let mut check = tokio::time::interval(Duration::from_millis(1));
        while !session.finished() {
            check.tick().await;
        }
    })
    .await
    .expect("network worker did not exit");
}

#[tokio::test]
async fn worker_exit_reports_exactly_one_terminal_event_after_the_backlog() {
    for expected in ["Connection closed", "bye", "网络任务意外结束，请重新连接。"] {
        let runtime = tokio::runtime::Handle::current();
        let mut session = QuicSession::spawn(move |worker| {
            for seq in [7, 8] {
                runtime.block_on(worker.incoming.send(ServerMessage::Pong { seq }))?;
            }
            match expected {
                "Connection closed" => Ok(()),
                "bye" => anyhow::bail!("bye"),
                _ => panic!("unexpected worker exit"),
            }
        })
        .unwrap();
        wait_for_exit(&session).await;
        assert!(session.send(ClientMessage::Ping { seq: 9 }).is_err());
        for wanted in [7, 8] {
            assert!(matches!(
                session.poll(),
                Some(NetworkEvent::Message(ServerMessage::Pong { seq })) if seq == wanted
            ));
        }
        assert!(matches!(
            session.poll(),
            Some(NetworkEvent::Disconnected(reason)) if reason == expected
        ));
        assert!(session.poll().is_none());
        session.close();
        assert!(session.poll().is_none());
    }
}

#[tokio::test]
async fn startup_failure_reports_the_first_error_once_and_preserves_the_identity() {
    let path = identity_path();
    let certificate = path.with_extension("missing").display().to_string();
    std::fs::create_dir_all(path.parent().unwrap()).unwrap();
    for (contents, expected) in [
        (
            "broken identity".into(),
            "client identity: invalid client UUID; original identity preserved".into(),
        ),
        (
            uuid::Uuid::new_v4().to_string(),
            format!("read server certificate: {certificate}"),
        ),
    ] {
        std::fs::write(&path, &contents).unwrap();
        let mut session = QuicSession::connect_file_identity(
            "127.0.0.1:1".parse().unwrap(),
            "visitor".into(),
            certificate.clone(),
            path.clone(),
        )
        .unwrap();
        wait_for_exit(&session).await;
        assert!(matches!(
            session.poll(),
            Some(NetworkEvent::Disconnected(reason)) if reason.starts_with(&expected)
        ));
        assert!(session.poll().is_none());
        assert_eq!(std::fs::read_to_string(&path).unwrap(), contents);
    }
}

#[tokio::test]
async fn close_during_certificate_loading_rejects_commands_before_the_worker_can_exit() {
    let (ready, loading) = oneshot::channel();
    let (release, proceed) = std::sync::mpsc::channel();
    let mut session = QuicSession::connect_with(
        "127.0.0.1:1".parse().unwrap(),
        "visitor".into(),
        identity_path(),
        move || {
            ready.send(()).unwrap();
            proceed.recv_timeout(DEADLINE)?;
            anyhow::bail!("late certificate error")
        },
    )
    .unwrap();
    timeout(DEADLINE, loading).await.unwrap().unwrap();
    assert!(session.poll().is_none());
    session.send(ClientMessage::Ping { seq: 1 }).unwrap();
    session.close();
    session.close();
    assert!(!session.finished());
    assert!(session.send(ClientMessage::Ping { seq: 2 }).is_err());
    assert!(session.poll().is_none());
    release.send(()).unwrap();
    wait_for_exit(&session).await;
    assert!(session.poll().is_none());
}

#[tokio::test]
async fn close_and_drop_wake_the_worker_and_discard_queued_and_late_events() {
    for explicit in [true, false] {
        let runtime = tokio::runtime::Handle::current();
        let (ready, queued) = oneshot::channel();
        let (observed, stopped) = oneshot::channel();
        let (release, closed) = std::sync::mpsc::channel();
        let mut session = QuicSession::spawn(move |mut worker| {
            runtime.block_on(worker.incoming.send(ServerMessage::Pong { seq: 1 }))?;
            ready.send(()).unwrap();
            closed.recv_timeout(DEADLINE)?;
            worker.shutdown.blocking_recv()?;
            for wanted in 0..64 {
                assert!(
                    matches!(worker.outgoing.try_recv(), Ok(ClientMessage::Ping { seq }) if seq == wanted)
                );
            }
            assert!(worker.outgoing.blocking_recv().is_none());
            assert!(runtime
                .block_on(worker.incoming.send(ServerMessage::Pong { seq: 2 }))
                .is_err());
            observed.send(()).unwrap();
            Ok(())
        })
        .unwrap();
        timeout(DEADLINE, queued).await.unwrap().unwrap();
        for seq in 0..64 {
            session.send(ClientMessage::Ping { seq }).unwrap();
        }
        assert!(session.send(ClientMessage::Ping { seq: 64 }).is_err());
        if explicit {
            session.close();
            assert!(session.poll().is_none());
            release.send(()).unwrap();
            wait_for_exit(&session).await;
            assert!(session.poll().is_none());
        } else {
            drop(session);
            release.send(()).unwrap();
        }
        timeout(DEADLINE, stopped).await.unwrap().unwrap();
    }
}

#[tokio::test]
async fn close_cancels_a_pending_identity_lock_without_waiting_for_unlock() {
    for existing in [false, true] {
        let path = identity_path();
        std::fs::create_dir_all(path.parent().unwrap()).unwrap();
        let held = std::fs::File::create_new(path.with_extension("uuid.lock")).unwrap();
        held.lock().unwrap();
        let original = uuid::Uuid::new_v4().to_string();
        if existing {
            std::fs::write(&path, &original).unwrap();
        }
        let identity = path.clone();
        let (ready, waiting) = oneshot::channel();
        let (certificate, mut attempted) = oneshot::channel();
        let runtime = tokio::runtime::Handle::current();
        let mut session = QuicSession::spawn(move |worker| {
            let startup = run_session(
                "127.0.0.1:1".parse()?,
                "visitor".into(),
                identity,
                || {
                    certificate.send(()).unwrap();
                    anyhow::bail!("unexpected certificate load")
                },
                worker,
            );
            runtime.block_on(async {
                tokio::pin!(startup);
                tokio::select! {
                    biased;
                    result = &mut startup => panic!("startup bypassed identity lock: {result:?}"),
                    _ = tokio::task::yield_now() => ready.send(()).unwrap(),
                }
                startup.await
            })
        })
        .unwrap();
        timeout(DEADLINE, waiting).await.unwrap().unwrap();
        session.close();
        assert!(session.send(ClientMessage::Ping { seq: 1 }).is_err());
        wait_for_exit(&session).await;
        assert!(session.poll().is_none());
        assert_eq!(
            attempted.try_recv(),
            Err(oneshot::error::TryRecvError::Closed)
        );
        drop(held);
        assert!(!path.with_extension("uuid.tmp").exists());
        if existing {
            assert_eq!(std::fs::read_to_string(path).unwrap(), original);
        } else {
            assert!(!path.exists());
        }
    }
}
