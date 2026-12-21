use super::*;
use crate::frontier::driving::Prediction;
use exa_protocol::{PlayerInput, AIR, GRAVEL, MAX_PENDING_INPUTS};
use exa_simulation::{grid::Grid, step_player_with_frontier, Mobility};

fn road() -> Grid {
    let mut map = Grid::unknown();
    let mut blocks = [AIR; 4096];
    blocks[3 * 256..4 * 256].fill(GRAVEL);
    assert!(map.apply_chunk([0, 0, 0], &blocks));
    map
}

fn forward() -> PlayerInput {
    PlayerInput {
        forward: 1.,
        ..Default::default()
    }
}

#[test]
fn old_prefix_executes_then_equal_ack_switches_once_and_new_sequences_skip_discarded_suffixes() {
    let mut s = walking();
    let (mut q, mut next, mut ack) = inputs::new();
    let input = forward();
    for expected in 1..=3 {
        assert!(inputs::submit(
            &mut q,
            &mut next,
            s.allows_input(),
            input.valid(),
            input,
            |seq, _| {
                assert_eq!(seq, expected);
                Ok(())
            }
        )
        .is_ok());
    }
    send(&mut s, BOARD);
    assert!(matches!(
        inputs::submit::<()>(
            &mut q,
            &mut next,
            s.allows_input(),
            true,
            input,
            |_, _| panic!("new walk input during board")
        ),
        Err(inputs::Reject::Waiting)
    ));
    assert_eq!(q, [(1, input), (2, input), (3, input)]);
    let waiting = frame(2, 1, Some(car(7, None)), None);
    let effect = waiting.apply(&mut s);
    assert_eq!(effect, Effect::Waiting);
    assert!(inputs::acknowledge(
        &mut q,
        &mut ack,
        waiting.world.seq,
        effect.switched()
    ));
    assert_eq!(q, [(2, input), (3, input)]);
    assert_eq!((ack, next), (1, 4));

    let boarded = frame(3, 1, Some(car(8, Some(ME))), Some(done(1, 8)));
    let candidate = s.prepare(&boarded.private, &boarded.scene).unwrap();
    let mut drive = Prediction::new(&boarded.scene, ME, boarded.world.body).unwrap();
    assert_eq!(candidate.effect(), Effect::Boarded(CAR));
    assert!(inputs::acknowledge(
        &mut q,
        &mut ack,
        boarded.world.seq,
        candidate.effect().switched()
    ));
    candidate.adopt();
    assert!(q.is_empty());
    assert_eq!((ack, next), (1, 4));
    assert!(matches!(
        inputs::submit(
            &mut q,
            &mut next,
            s.allows_input(),
            true,
            input,
            |seq, _| Ok(seq)
        ),
        Ok(4)
    ));
    let map = road();
    drive.replay(&map, &q).unwrap();
    let predicted = drive.sample();
    assert_eq!(predicted.predicted_revision(), 9);
    assert_eq!(predicted.state.speed_mm_s(), 150);
    let echo = frame(4, 1, Some(car(8, Some(ME))), Some(done(1, 8)));
    let effect = echo.apply(&mut s);
    assert_eq!(effect, Effect::Unchanged);
    assert!(inputs::acknowledge(
        &mut q,
        &mut ack,
        echo.world.seq,
        effect.switched()
    ));
    assert_eq!(q, [(4, input)]);

    assert_eq!(
        s.submit(LEAVE, VIEW, |_| Err::<(), _>("full".into())),
        Err(SubmitError::Transport("full".into()))
    );
    assert!(s.allows_input());
    assert_eq!(drive.sample(), predicted);
    assert_eq!(s.driving().unwrap().revision, 8);
    assert_eq!(send(&mut s, LEAVE).request_id, 2);
    assert!(matches!(
        inputs::submit::<()>(
            &mut q,
            &mut next,
            s.allows_input(),
            true,
            input,
            |_, _| panic!("new driving input during leave")
        ),
        Err(inputs::Reject::Waiting)
    ));
    let left = frame(5, 1, None, Some(done(2, 9)));
    let effect = left.apply(&mut s);
    assert_eq!(effect, Effect::Left(CAR));
    assert!(inputs::acknowledge(
        &mut q,
        &mut ack,
        left.world.seq,
        effect.switched()
    ));
    assert!(q.is_empty());
    assert_eq!((ack, next), (1, 5));
    assert!(matches!(
        inputs::submit(
            &mut q,
            &mut next,
            s.allows_input(),
            true,
            input,
            |seq, _| Ok(seq)
        ),
        Ok(5)
    ));
    assert!(inputs::acknowledge(
        &mut q,
        &mut ack,
        left.world.seq,
        left.apply(&mut s).switched()
    ));
    assert_eq!(q, [(5, input)]);
    let walked = frame(6, 5, None, Some(done(2, 9)));
    assert!(inputs::acknowledge(
        &mut q,
        &mut ack,
        walked.world.seq,
        walked.apply(&mut s).switched()
    ));
    assert!(q.is_empty());
    assert_eq!((ack, next), (5, 6));
}

#[test]
fn rejected_board_replays_only_unexecuted_walks_even_if_another_driver_won() {
    let mut s = walking();
    let (mut q, mut next, mut ack) = inputs::new();
    let input = forward();
    for _ in 0..2 {
        assert!(
            inputs::submit(&mut q, &mut next, s.allows_input(), true, input, |_, _| Ok(
                ()
            ))
            .is_ok()
        );
    }
    send(&mut s, BOARD);
    let denied = frame(
        2,
        1,
        Some(car(8, Some(OTHER))),
        Some(reply(1, false, Some(CAR), None)),
    );
    let effect = denied.apply(&mut s);
    assert_eq!(effect, Effect::Rejected);
    assert!(s.allows_input() && s.driving().is_none());
    assert!(inputs::acknowledge(
        &mut q,
        &mut ack,
        denied.world.seq,
        effect.switched()
    ));
    let map = road();
    let body = inputs::replay(
        &q,
        denied.world.body,
        |_| true,
        |mut body, input| {
            step_player_with_frontier(
                &mut body,
                input,
                false,
                &map,
                denied.scene.walkers(),
                Mobility::default(),
                denied.scene.obstacles(),
            );
            body
        },
    );
    assert_ne!(body.position, denied.world.body.position);
    assert_eq!(q, [(2, input)]);
    assert_eq!((ack, next), (1, 3));
    assert_eq!(s.submit(BOARD, VIEW, Ok), Err(SubmitError::WrongTarget));
}

#[test]
fn rejected_leave_keeps_drive_suffix_and_does_not_reuse_a_request() {
    let mut s = frame(1, 0, Some(car(8, Some(ME))), None).start();
    let (mut q, mut next, mut ack) = inputs::new();
    let input = forward();
    for _ in 0..2 {
        assert!(
            inputs::submit(&mut q, &mut next, s.allows_input(), true, input, |_, _| Ok(
                ()
            ))
            .is_ok()
        );
    }
    send(&mut s, LEAVE);
    let denied = frame(
        2,
        1,
        Some(car(10, Some(ME))),
        Some(reply(1, false, Some(CAR), None)),
    );
    let effect = denied.apply(&mut s);
    assert_eq!(effect, Effect::Rejected);
    assert!(inputs::acknowledge(
        &mut q,
        &mut ack,
        denied.world.seq,
        effect.switched()
    ));
    let mut prediction = Prediction::new(&denied.scene, ME, denied.world.body).unwrap();
    prediction.replay(&road(), &q).unwrap();
    assert_eq!(prediction.applied(), 1);
    assert_eq!(prediction.sample().predicted_revision(), 11);
    assert_eq!(s.driving().unwrap().revision, 10);
    assert_eq!(q, [(2, input)]);
    assert_eq!((ack, next), (1, 3));
    assert!(s.allows_input());
    assert_eq!(send(&mut s, LEAVE).request_id, 2);
    assert_eq!(denied.apply(&mut s), Effect::Waiting);
    assert!(!s.allows_input());
}

#[test]
fn maintenance_keeps_inputs_open_respects_capacity_and_preserves_existing_ack_policy() {
    let mut s = walking();
    send(&mut s, Inspect { id: CAR });
    let (mut q, mut next, mut ack) = inputs::new();
    let input = forward();
    assert!(matches!(
        inputs::submit(
            &mut q,
            &mut next,
            s.allows_input(),
            true,
            input,
            |_, _| Err::<(), _>("transport".into())
        ),
        Err(inputs::Reject::Transport(_))
    ));
    assert_eq!(next, 1);
    assert!(q.is_empty());
    for _ in 0..MAX_PENDING_INPUTS {
        assert!(
            inputs::submit(&mut q, &mut next, s.allows_input(), true, input, |_, _| Ok(
                ()
            ))
            .is_ok()
        );
    }
    assert!(matches!(
        inputs::submit::<()>(
            &mut q,
            &mut next,
            s.allows_input(),
            true,
            input,
            |_, _| panic!()
        ),
        Err(inputs::Reject::Full)
    ));
    assert_eq!(next, MAX_PENDING_INPUTS as u32 + 1);
    let future = next + 1;
    let inspected = frame(2, future, Some(car(7, None)), Some(done(1, 7)));
    let effect = inspected.apply(&mut s);
    assert_eq!(effect, Effect::Completed);
    assert!(inputs::acknowledge(
        &mut q,
        &mut ack,
        inspected.world.seq,
        effect.switched()
    ));
    assert_eq!(ack, future);
    assert_eq!(next, MAX_PENDING_INPUTS as u32 + 1);
    assert!(q.is_empty());
    assert!(!inputs::acknowledge(&mut q, &mut ack, future - 1, false));
    assert_eq!(ack, future);
}
