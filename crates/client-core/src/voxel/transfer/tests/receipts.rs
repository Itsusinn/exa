use super::*;

#[test]
fn recipient_and_wire_shape_precede_request_and_seat_checks() {
    let mut stream = walking();
    let request = send(&mut stream, BOARD);
    let mut bad = frame(2, 0, Some(car(8, Some(ME))), None);
    // Inject a malformed private record after the outer validation.
    bad.private.vehicle_result = Some(done(0, 8));
    bad.private.generation += 1;
    assert_eq!(bad.error(&mut stream), FrameError::Recipient);
    bad.private.generation = LIFE;
    assert_eq!(bad.error(&mut stream), FrameError::InvalidResult);
    assert_eq!(stream.pending(), Some(&request));
    assert_eq!(stream.driving(), None);
}

#[test]
fn identity_and_seat_errors_keep_their_precedence_over_bad_revisions() {
    use FrameError::{Binding, ConflictingResult};
    let seated = Some(car(8, Some(ME)));
    for (action, result, expected) in [
        // A mismatched target wins even if a rejection also changes seats.
        (
            BOARD,
            reply(1, false, Some(12), Some(8)),
            ConflictingResult(1),
        ),
        (BOARD, reply(1, false, Some(CAR), Some(8)), Binding),
        (
            Inspect { id: CAR },
            reply(1, true, Some(CAR), None),
            Binding,
        ),
        (Close, reply(1, false, None, None), Binding),
    ] {
        let mut stream = walking();
        let request = send(&mut stream, action);
        assert_eq!(
            frame(2, 0, seated, Some(result)).error(&mut stream),
            expected
        );
        assert_eq!(stream.pending(), Some(&request));
    }

    let mut stream = walking();
    send(&mut stream, BOARD);
    assert_eq!(
        frame(2, 0, None, Some(done(1, 9))).error(&mut stream),
        ConflictingResult(1)
    );
    let mut stream = frame(1, 0, seated, None).start();
    let request = send(&mut stream, LEAVE);
    for (id, expected) in [(12, ConflictingResult(1)), (CAR, Binding)] {
        let result = reply(1, true, Some(id), None);
        assert_eq!(
            frame(2, 0, seated, Some(result)).error(&mut stream),
            expected
        );
        assert_eq!(stream.pending(), Some(&request));
    }
}

#[test]
fn waiting_selection_does_not_replace_the_enqueued_target() {
    let mut stream = walking();
    let request = send(&mut stream, BOARD);
    let updated = car(9, None);
    let changed = frame(2, 0, Some(updated), None);
    assert_eq!(changed.apply(&mut stream), Effect::Waiting);
    let seated = Some(car(10, Some(ME)));
    assert_eq!(
        frame(3, 0, seated, Some(done(1, 10))).error(&mut stream),
        FrameError::ConflictingResult(1)
    );
    assert_eq!(stream.pending(), Some(&request));
    let denied = reply(1, false, Some(CAR), None);
    assert_eq!(
        frame(3, 0, Some(updated), Some(denied)).apply(&mut stream),
        Effect::Rejected
    );
    assert_eq!(
        stream.submit(BOARD, VIEW, Ok),
        Err(SubmitError::WrongTarget)
    );
    let current = Board {
        target: updated.target,
    };
    assert_eq!(send(&mut stream, current).request_id, 2);
    assert_eq!(
        frame(4, 0, Some(car(12, Some(ME))), Some(done(2, 10))).apply(&mut stream),
        Effect::Boarded(CAR)
    );
}

#[test]
fn seated_maintenance_can_fail_and_close_can_succeed_as_driving_advances() {
    let mut stream = frame(1, 0, Some(car(8, Some(ME))), None).start();
    let request = send(&mut stream, Inspect { id: CAR });
    let moved = Some(car(9, Some(ME)));
    assert_eq!(
        frame(2, 1, moved, Some(done(1, 9))).error(&mut stream),
        FrameError::ConflictingResult(1)
    );
    assert_eq!(stream.pending(), Some(&request));
    let rejected = reply(1, false, Some(CAR), None);
    assert_eq!(
        frame(2, 1, moved, Some(rejected.clone())).apply(&mut stream),
        Effect::Rejected
    );
    let close = send(&mut stream, Close);
    assert_eq!(
        frame(3, 1, Some(car(8, Some(ME))), Some(rejected)).error(&mut stream),
        FrameError::Binding
    );
    assert_eq!(stream.pending(), Some(&close));
    let advanced = car(10, Some(ME));
    let closed = reply(2, true, None, None);
    assert_eq!(
        frame(3, 2, Some(advanced), Some(closed)).apply(&mut stream),
        Effect::Completed
    );
    assert_eq!(stream.driving(), Some(advanced.target));
}
