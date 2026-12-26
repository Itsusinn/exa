use super::*;

#[test]
fn sandbox_walk_uses_dynamic_chassis_and_replays_only_after_real_sections() {
    let mut c = client(Sandbox);
    let mut parked = car(7, None);
    parked.anchor = [5.5, 4., 7.4];
    let _ = Packet::new(90, 0)
        .sandbox()
        .cars(vec![parked])
        .adopt(&mut c);
    assert!(c.online().unwrap().transfer().is_none());
    assert_eq!(
        c.request_vehicle(SOURCE, board(), never),
        Err(SubmitError::Unavailable)
    );
    let (tx, rx) = sync_channel(1);
    c.input(forward(), |m| tx.try_send(m).map_err(|e| e.to_string()))
        .unwrap();
    let first = c.body;
    assert!(c
        .input(forward(), |m| tx.try_send(m).map_err(|e| e.to_string()))
        .is_err());
    assert_eq!(first, c.body);
    assert!(matches!(
        rx.try_recv().unwrap(),
        ClientMessage::Input3d {
            seq: 1,
            generation: 0,
            ..
        }
    ));
    for seq in 2..=MAX_PENDING_INPUTS as u32 {
        c.input(forward(), |m| {
            assert!(matches!(m, ClientMessage::Input3d { seq: n, .. } if n == seq));
            Ok(())
        })
        .unwrap();
    }
    assert!(c.input(forward(), never).is_err());
    let blocked = c.body;
    let stop =
        VehiclePose::new(parked.anchor, 0.).unwrap().bounds().max[2] + exa_simulation::RADIUS;
    assert!((blocked.position[2] - stop).abs() < 0.006);
    let _ = Packet::new(91, 0).sandbox().adopt(&mut c);
    let clear = c.body;
    assert!(clear.position[2] < blocked.position[2]);
    c.receive_aux(SOURCE, ServerMessage::UnloadColumn { column: [0, 0] })
        .unwrap();
    assert_eq!(c.body, c.authoritative_body());
    for y in (0..WORLD_HEIGHT).step_by(16) {
        c.receive_aux(SOURCE, chunk([0, y, 0])).unwrap();
    }
    assert_eq!(c.body, clear);
    assert_eq!(c.pending.len(), MAX_PENDING_INPUTS);
    assert_eq!(c.last_ack(), 0);
}

#[test]
fn correction_replays_with_adopted_leg_wounds_and_keeps_existing_future_ack_contract() {
    let mut c = client(Survival);
    let _ = Packet::new(100, 0).adopt(&mut c);
    c.input(forward(), |_| Ok(())).unwrap();
    assert_eq!(c.body.velocity[2], -exa_simulation::SPEED);
    let mut hurt = Packet::new(101, 0);
    hurt.world.survival.as_mut().unwrap().needs.wounds[BodyPart::LeftLeg as usize].damage = 100;
    let _ = hurt.adopt(&mut c);
    assert!((c.body.velocity[2] + 0.7 * exa_simulation::SPEED).abs() < 1e-6);
    c.input(forward(), |_| Ok(())).unwrap();
    assert!((c.body.velocity[2] + 0.7 * exa_simulation::SPEED).abs() < 1e-6);
    let _ = Packet::new(102, 10).adopt(&mut c);
    assert_eq!((c.last_ack(), c.next_seq), (10, 3));
    assert!(c.pending.is_empty());
    assert_eq!(Packet::new(103, 9).deliver(&mut c), Err(Error::Order));
    assert_eq!(c.last_ack(), 10);
}

#[test]
fn driver_correction_reanchors_same_suffix_and_ignores_failed_send() {
    let mut c = client(Survival);
    let local = car(7, Some(ME));
    let other = VehicleSnapshot {
        target: VehicleTarget {
            id: 12,
            revision: 8,
        },
        anchor: [13., 4., 9.],
        ..car(8, Some(2))
    };
    let _ = Packet::new(64, 0).cars(vec![local, other]).adopt(&mut c);
    let scene = c.online().unwrap().scene().unwrap();
    assert!(scene.walkers().is_empty());
    assert_eq!(scene.driven_by(2).unwrap().0, &other);
    let before = c.body;
    assert!(c.input(forward(), |_| Err("full".into())).is_err());
    assert_eq!(c.body, before);
    assert!(c.pending.is_empty());
    for _ in 0..3 {
        c.input(forward(), |_| Ok(())).unwrap();
    }
    assert_eq!(c.online().unwrap().prediction().unwrap().applied(), 3);
    let moved = VehicleSnapshot {
        anchor: [6., 4., 8.],
        ..car(8, Some(ME))
    };
    let _ = Packet::new(65, 1).cars(vec![moved, other]).adopt(&mut c);
    let state = c.online().unwrap();
    let mut expected =
        driving::Prediction::new(state.scene().unwrap(), ME, c.authoritative_body()).unwrap();
    expected.step(&c.terrain, forward()).unwrap();
    expected.step(&c.terrain, forward()).unwrap();
    assert_eq!(state.prediction().unwrap().sample(), expected.sample());
    assert_eq!(c.body, expected.sample().body);
    assert_eq!(c.body.position[0], 6.);
    assert_eq!(c.pending.len(), 2);
    assert_eq!(c.last_ack(), 1);
    let _ = Packet::new(66, 1)
        .cars(vec![car(9, Some(ME))])
        .adopt(&mut c);
    assert_eq!(c.body.position[0], 8.);
    assert_eq!(c.online().unwrap().prediction().unwrap().applied(), 2);
}

#[test]
fn unknown_drive_trial_freezes_suffix_until_chunk_message_replays_from_anchor() {
    let mut c = client(Survival);
    let local = VehicleSnapshot {
        speed_mm_s: BOOST_MM_S,
        anchor: [8., 4., 1.6],
        ..car(7, Some(ME))
    };
    let _ = Packet::new(14, 0).cars(vec![local]).adopt(&mut c);
    c.receive_aux(SOURCE, ServerMessage::UnloadColumn { column: [0, -1] })
        .unwrap();
    let gas = PlayerInput {
        sprint: true,
        ..forward()
    };
    c.input(gas, |_| Ok(())).unwrap();
    let prefix = c.body;
    c.input(gas, |_| Ok(())).unwrap();
    c.input(PlayerInput { jump: true, ..gas }, |_| Ok(()))
        .unwrap();
    assert_eq!(c.body, prefix);
    assert_eq!(c.online().unwrap().pause(), Some(driving::Pause::Unknown));
    assert_eq!(c.online().unwrap().prediction().unwrap().applied(), 1);
    c.receive_aux(SOURCE, chunk([0, 0, -16])).unwrap();
    let state = c.online().unwrap();
    assert_eq!(state.pause(), None);
    let driver = state.prediction().unwrap();
    assert_eq!(driver.applied(), 3);
    assert_eq!(driver.sample().state.speed_mm_s(), 10150);
    assert_eq!(c.body, driver.sample().body);
    assert_ne!(c.body, prefix);
    assert_eq!((c.last_ack(), c.pending.len()), (0, 3));
}

#[test]
fn board_and_leave_wait_reject_replay_switch_once_without_ack_fabrication() {
    let mut c = client(Survival);
    let _ = Packet::new(20, 0).selected().adopt(&mut c);
    assert_eq!(c.spawn_rotation, VIEW);
    for _ in 0..3 {
        c.input(forward(), |_| Ok(())).unwrap();
    }
    let (tx, rx) = sync_channel(1);
    let enqueue = |r| tx.try_send(r).map_err(|e| e.to_string());
    let one = c.request_vehicle(SOURCE, board(), enqueue).unwrap();
    assert_eq!(one.request_id, 1);
    assert!(c.input(forward(), never).is_err());
    assert!(c.request_vehicle(SOURCE, board(), never).is_err());
    let waiting = Packet::new(21, 1).selected().adopt(&mut c);
    assert_eq!(waiting.vehicle, transfer::Effect::Waiting);
    assert_eq!(c.pending.len(), 2);
    assert!(c.body.position[2] < c.authoritative_body().position[2]);
    let mut rejected = Packet::new(22, 1).selected();
    rejected.view().vehicle_result = Some(receipt(1, None));
    let walked = c.body;
    let effect = rejected.adopt(&mut c);
    assert_eq!(effect.vehicle, transfer::Effect::Rejected);
    assert!(!effect.reset_interpolation);
    assert_eq!(walked, c.body);
    assert!(matches!(
        c.request_vehicle(SOURCE, board(), enqueue),
        Err(SubmitError::Vehicle(transfer::SubmitError::Transport(_)))
    ));
    assert_eq!(rx.try_recv().unwrap(), one);
    c.input(forward(), |_| Ok(())).unwrap();
    assert_eq!(
        c.request_vehicle(SOURCE, board(), enqueue)
            .unwrap()
            .request_id,
        2
    );
    let mut seated = Packet::new(23, 1).cars(vec![car(8, Some(ME))]);
    seated.view().vehicle_result = Some(receipt(2, Some(8)));
    let effect = seated.clone().adopt(&mut c);
    assert_eq!(effect.vehicle, transfer::Effect::Boarded(CAR));
    assert!(effect.reset_interpolation);
    assert_eq!((c.last_ack(), c.next_seq, c.pending.len()), (1, 5, 0));
    assert_eq!(c.spawn_rotation, VIEW);
    c.input(forward(), |_| Ok(())).unwrap();
    let driven = c.body;
    seated.frontier.tick = 24;
    assert!(!seated.clone().adopt(&mut c).reset_interpolation);
    assert_eq!(c.body, driven);
    assert_eq!(
        c.request_vehicle(SOURCE, leave(), |_| Ok(()))
            .unwrap()
            .request_id,
        3
    );
    assert!(c.input(forward(), never).is_err());
    seated.frontier.tick = 25;
    seated.view().vehicle_result = Some(receipt(3, None));
    assert_eq!(seated.adopt(&mut c).vehicle, transfer::Effect::Rejected);
    assert_eq!(c.body, driven);
    assert_eq!(c.pending.len(), 1);
    c.request_vehicle(SOURCE, leave(), |_| Ok(())).unwrap();
    // A different driver already occupies the car, spending one more revision.
    let mut left = Packet::new(26, 1).cars(vec![car(10, Some(2))]);
    left.view().vehicle_result = Some(receipt(4, Some(9)));
    let effect = left.adopt(&mut c);
    assert!(effect.reset_interpolation);
    assert_eq!(effect.vehicle, transfer::Effect::Left(CAR));
    assert!(c.online().unwrap().prediction().is_none());
    assert!(c.pending.is_empty());
    assert_eq!(c.last_ack(), 1);
    c.input(forward(), |m| {
        assert!(matches!(m, ClientMessage::Input3d { seq: 6, .. }));
        Ok(())
    })
    .unwrap();
}
