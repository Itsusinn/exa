use super::*;

fn calculation(request_id: u64) -> ClientMessage {
    ClientMessage::Distillation(DistillationCommand::Calculate {
        request_id,
        spec: DistillationSpec::default(),
    })
}

fn completed(request_id: u64, spec: DistillationSpec) -> ServerMessage {
    let mut result = exa_industry_fixtures::design_result();
    result.spec = spec;
    let reply = DistillationReply {
        request_id,
        status: DistillationStatus::Completed,
        message: "done".into(),
        result: Some(result),
    };
    assert!(reply.valid());
    ServerMessage::Distillation(reply)
}

#[test]
fn matching_id_cannot_publish_a_result_for_different_parameters() {
    let mut session = Session::default();
    let peer = fixture::Peer::attach(&mut session);
    peer.login(&mut session);
    assert!(session.open_distillation());
    let spec = DistillationSpec::default();
    let mut other = spec.clone();
    other.feed_mol_s = spec.feed_mol_s.next_up();
    assert!(session.calculate_distillation(spec.clone()));
    assert_eq!(peer.outgoing.try_recv().unwrap(), calculation(1));
    peer.push(completed(1, other.clone()));
    peer.push(completed(1, spec.clone()));
    session.tick();
    let rejected = session.distillation_reply().unwrap();
    assert_eq!(rejected.status, DistillationStatus::Failed);
    assert_eq!(rejected.request_id, 1);
    assert_eq!(
        rejected.message,
        "计算回执与提交参数或任务状态不符，未发布结果。"
    );
    assert!(rejected.valid() && rejected.result.is_none());
    assert_eq!(session.distillation_spec(), Some(&spec));
    assert!(!session.distillation_pending());

    // A late copy of the same report must not terminate the new matching job.
    assert!(session.calculate_distillation(other.clone()));
    peer.push(completed(1, other.clone()));
    // The transport model filters malformed envelopes before correlation.
    let ServerMessage::Distillation(mut malformed) = completed(2, other.clone()) else {
        unreachable!()
    };
    malformed.result.as_mut().unwrap().stages.pop();
    peer.push(ServerMessage::Distillation(malformed));
    session.tick();
    assert!(session.distillation_pending());
    assert!(session.distillation_reply().is_none());
    peer.push(completed(2, other.clone()));
    session.tick();
    let accepted = session.distillation_reply().unwrap();
    assert_eq!(accepted.status, DistillationStatus::Completed);
    assert_eq!(accepted.result.as_ref().unwrap().spec, other);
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
