use super::*;

fn calculation(request_id: u64) -> ClientMessage {
    ClientMessage::Distillation(DistillationCommand::Calculate {
        request_id,
        spec: DistillationSpec::default(),
    })
}

#[test]
fn reopening_flushes_cancel_before_retry_and_ignores_old_replies() {
    let mut session = Session::default();
    let peer = fixture::Peer::attach(&mut session);
    peer.login(&mut session);
    assert!(session.open_distillation());
    assert!(session.calculate_distillation(DistillationSpec::default()));
    session.close_distillation();
    assert!(session.distillation_cancel_pending());
    assert!(session.open_distillation());
    assert_eq!(peer.outgoing.try_recv().unwrap(), calculation(1));

    // Retrying before tick gives the only available slot to the old cancellation.
    assert!(!session.calculate_distillation(DistillationSpec::default()));
    assert!(!session.distillation_pending() && !session.distillation_cancel_pending());
    assert!(session.distillation_spec().is_none());
    assert_eq!(
        peer.outgoing.try_recv().unwrap(),
        ClientMessage::Distillation(DistillationCommand::Cancel { request_id: 1 })
    );
    assert!(session.calculate_distillation(DistillationSpec::default()));
    assert_eq!(peer.outgoing.try_recv().unwrap(), calculation(2));

    for (request_id, status) in [
        (2, DistillationStatus::Running),
        (1, DistillationStatus::Cancelled),
        (1, DistillationStatus::Failed),
    ] {
        peer.push(ServerMessage::Distillation(DistillationReply {
            request_id,
            status,
            message: "reply".into(),
            result: None,
        }));
    }
    session.tick();
    assert!(session.distillation_pending());
    let progress = session.distillation_reply().unwrap();
    assert_eq!(
        (progress.request_id, progress.status),
        (2, DistillationStatus::Running)
    );
    assert!(peer.outgoing.try_recv().is_err());
}

#[test]
fn welcome_drops_unsent_cancel_but_keeps_the_next_job_id() {
    let mut session = Session::default();
    let peer = fixture::Peer::attach(&mut session);
    peer.login(&mut session);
    assert!(session.open_distillation());
    assert!(session.calculate_distillation(DistillationSpec::default()));
    session.cancel_distillation();
    assert!(session.distillation_cancel_pending());
    assert_eq!(peer.outgoing.try_recv().unwrap(), calculation(1));

    peer.login(&mut session);
    assert!(!session.distillation_open() && !session.distillation_cancel_pending());
    assert!(peer.outgoing.try_recv().is_err());
    assert!(session.open_distillation());
    assert!(session.calculate_distillation(DistillationSpec::default()));
    assert_eq!(peer.outgoing.try_recv().unwrap(), calculation(2));
}
