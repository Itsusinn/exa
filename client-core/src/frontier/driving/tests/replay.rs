use super::*;

#[test]
fn uncertain_impact_probes_defer_damage_until_adjacent_section_arrives() {
    let mut map = road();
    let mut local = car(drive::PEDAL_MM_S);
    local.anchor = [1.5, 4., 6.2];
    map.set([1, 4, 4], STONE);
    let mut prediction = solo(local);
    let pending = VecDeque::from([(9, gas())]);
    // The primary wall is known. The conservative probe box also reaches
    // the missing section west of the car. Do not publish tentative wear.
    assert_eq!(prediction.replay(&map, &pending), Err(Pause::Unknown));
    assert_eq!(prediction.sample().row, local);
    let road = map.chunk([0, 0, 0]);
    assert!(map.apply_chunk([-16, 0, 0], &road));
    prediction.replay(&map, &pending).unwrap();
    assert_eq!(prediction.applied(), 1);
    assert_eq!(prediction.sample().state.speed_mm_s(), 0);
    assert!(prediction.sample().durability()[0].unwrap() < 100);
    assert_eq!(
        prediction.sample().fuel_millijoules(),
        local.fuel_millijoules
    );
}

#[test]
fn borrowed_suffix_restarts_at_authority_even_after_incremental_steps() {
    let map = road();
    let local = car(drive::PEDAL_MM_S);
    let scene = frame(local, &[], vec![], vec![]);
    let original = scene.rows().clone();
    let mut prediction = Prediction::new(&scene, 1, body(local)).unwrap();
    let anchor = prediction.sample();
    assert_eq!(anchor.vehicle_id(), local.target.id);
    assert_eq!(anchor.row, local);
    assert_eq!(anchor.body, body(local));
    let turn = PlayerInput {
        strafe: -1.,
        yaw: 1.5,
        ..gas()
    };
    let pending = VecDeque::from([(42, gas()), (43, turn)]);
    let before = pending.clone();
    for &(_, input) in &pending {
        prediction.step(&map, input).unwrap();
    }
    let advanced = prediction.sample();
    assert_eq!(
        advanced.fuel_millijoules(),
        local.fuel_millijoules - 61_500 - 63_000
    );
    assert_eq!(advanced.predicted_revision(), 9);
    assert_eq!(advanced.view(), [turn.yaw, turn.pitch]);
    for _ in 0..2 {
        prediction.replay(&map, &pending).unwrap();
        assert_eq!(prediction.sample(), advanced);
        assert_eq!(prediction.applied(), 2);
    }
    assert_eq!(pending, before);
    prediction.replay(&map, &VecDeque::new()).unwrap();
    assert_eq!(prediction.sample(), anchor);
    assert_eq!(prediction.applied(), 0);
    assert_eq!(scene.rows(), &original);
    assert_eq!(scene.driven_by(1), Some((&local, anchor.state)));
}

#[test]
fn correction_replaces_both_anchor_and_obstacles_even_with_the_same_suffix() {
    let map = road();
    let pending = VecDeque::from([(102, gas())]);
    let mut old = solo(car(0));
    old.replay(&map, &pending).unwrap();
    assert_eq!(old.sample().state.speed_mm_s(), 150);

    let mut corrected = car(0);
    corrected.anchor[0] = 12.;
    corrected.target.revision = 14;
    let blocker = player(3, [12., 4., 9. - 1.393]);
    let scene = frame(corrected, &[], vec![blocker], vec![]);
    let mut new = Prediction::new(&scene, 1, body(corrected)).unwrap();
    new.replay(&map, &pending).unwrap();
    assert_eq!(new.sample().body, body(corrected));
    assert_eq!(new.sample().predicted_revision(), 14);
    assert_eq!(new.sample().view(), [gas().yaw, gas().pitch]);
    assert_ne!(new.sample().body, old.sample().body);

    let mut clear = solo(corrected);
    clear.replay(&map, &pending).unwrap();
    assert_eq!(clear.sample().predicted_revision(), 15);
    assert!(clear.sample().body.position[2] < corrected.anchor[2]);
    assert_eq!(scene.rows().vehicles(), &[corrected]);
}

#[test]
fn unknown_after_valid_prefix_freezes_every_field_until_rebuilt_from_anchor() {
    let mut map = road();
    let mut local = car(drive::BOOST_MM_S);
    local.anchor[2] = 1.6;
    let mut prediction = solo(local);
    let later = PlayerInput { yaw: 0.2, ..gas() };
    let brake = PlayerInput {
        jump: true,
        yaw: -2.,
        ..later
    };
    let pending = VecDeque::from([(10, gas()), (11, later), (12, brake)]);
    let before = pending.clone();
    prediction.step(&map, gas()).unwrap();
    let prefix = prediction.sample();
    assert_eq!(prefix.fuel_millijoules(), local.fuel_millijoules - 105_000);
    assert_eq!(prediction.replay(&map, &pending), Err(Pause::Unknown));
    assert_eq!(prediction.applied(), 1);
    assert_eq!(prediction.sample(), prefix);
    fill(&mut map, -16);
    assert_eq!(prediction.step(&map, brake), Err(Pause::Unknown));
    assert_eq!(prediction.sample(), prefix);
    prediction.replay(&map, &pending).unwrap();
    assert_eq!(prediction.applied(), 3);
    let after = prediction.sample();
    assert_eq!(after.predicted_revision(), 10);
    assert_eq!(after.durability(), local.durability);
    assert_eq!(after.fuel_millijoules(), local.fuel_millijoules - 210_000);
    assert_eq!(after.state.speed_mm_s(), 10_150);
    assert_eq!(after.view(), [brake.yaw, brake.pitch]);
    assert_eq!(pending, before);
}

#[test]
fn invalid_start_or_control_cannot_publish_a_fake_stop_or_look() {
    let local = car(drive::PEDAL_MM_S);
    let mut prediction = solo(local);
    let anchor = prediction.sample();
    let good = VecDeque::from([(22, gas())]);
    assert_eq!(
        prediction.replay(&Grid::unknown(), &good),
        Err(Pause::InvalidStart(Blocked::Unknown))
    );
    assert_eq!(prediction.sample(), anchor);
    let mut map = road();
    map.set([8, 6, 9], STONE);
    assert_eq!(
        prediction.replay(&map, &good),
        Err(Pause::InvalidStart(Blocked::Terrain))
    );
    assert_eq!(prediction.sample(), anchor);
    map.set([8, 6, 9], AIR);
    let invalid = PlayerInput {
        strafe: f32::NAN,
        ..gas()
    };
    let bad = VecDeque::from([(22, invalid), (23, gas())]);
    assert_eq!(
        prediction.replay(&map, &bad),
        Err(Pause::Drive(DriveError::InvalidInput))
    );
    assert_eq!(prediction.applied(), 0);
    assert_eq!(prediction.sample(), anchor);
    prediction.replay(&map, &good).unwrap();
    assert_eq!(prediction.sample().state.speed_mm_s(), 6_150);
}

#[test]
fn full_window_advances_exactly_sixteen_steps_and_never_truncates_overflow() {
    let map = road();
    let local = car(0);
    let mut prediction = solo(local);
    let mut pending: VecDeque<_> = (1..=16).map(|seq| (seq, gas())).collect();
    assert_eq!(pending.len(), MAX_PENDING_INPUTS);
    prediction.replay(&map, &pending).unwrap();
    let full = prediction.sample();
    assert_eq!(prediction.applied(), 16);
    assert_eq!(full.state.speed_mm_s(), 2_400);
    assert_eq!(full.predicted_revision(), 23);
    assert_eq!(prediction.step(&map, gas()), Err(Pause::WindowExceeded));
    assert_eq!(prediction.sample(), full);
    pending.push_back((17, gas()));
    assert_eq!(
        prediction.replay(&map, &pending),
        Err(Pause::WindowExceeded)
    );
    assert_eq!(prediction.applied(), 0);
    assert_eq!(prediction.sample().row, local);
    assert_eq!(pending.len(), 17);
}

#[test]
fn reserved_leave_revision_keeps_gaze_when_only_the_motion_trial_is_unknown() {
    let mut map = road();
    let mut local = car(0);
    local.target.revision = MAX_REVISION - 1;
    // At yaw zero the nose starts 2 mm inside the known section.
    // The first 150 mm/s tick would carry it 3 mm into the missing one.
    local.anchor = [8., 4., 1.102];
    let scene = frame(local, &[], vec![], vec![]);
    let mut prediction = Prediction::new(&scene, 1, body(local)).unwrap();
    let start = prediction.sample();
    let near = Neighborhood {
        map: &map,
        actors: &[],
        vehicles: &[],
    };
    assert_eq!(near.check(start.state.pose, true), Ok(()));
    let assembly = local.validated_assembly().unwrap();
    let trial = drive::step(&near, start.state, assembly, gas()).unwrap();
    assert_eq!(trial.stop, Some(Stop::Blocked(Blocked::Unknown)));

    let later = PlayerInput {
        yaw: 2.,
        pitch: -0.8,
        ..gas()
    };
    let pending = VecDeque::from([(41, gas()), (42, later)]);
    let before = pending.clone();
    let gaze_only = |input: PlayerInput| {
        let mut expected = start;
        let driver = expected.row.driver.as_mut().unwrap();
        driver.yaw = input.yaw;
        driver.pitch = input.pitch;
        expected
    };
    assert_eq!(prediction.step(&map, gas()), Ok(None));
    assert_eq!(prediction.applied(), 1);
    assert_eq!(prediction.sample(), gaze_only(gas()));
    assert_eq!(prediction.replay(&map, &pending), Ok(()));
    assert_eq!(prediction.applied(), 2);
    assert_eq!(prediction.sample(), gaze_only(later));
    assert_eq!(prediction.sample().row.validated_assembly(), Some(assembly));
    assert_eq!(
        prediction.sample().fuel_millijoules(),
        local.fuel_millijoules
    );
    assert_eq!(prediction.sample().predicted_revision(), MAX_REVISION - 1);
    assert_eq!(prediction.sample().body, body(local));
    assert_eq!(scene.driven_by(1), Some((&local, start.state)));
    assert_eq!(pending, before);

    // Reserving Leave never bypasses shared validation of the current tick.
    assert_eq!(
        prediction.replay(&Grid::unknown(), &pending),
        Err(Pause::InvalidStart(Blocked::Unknown))
    );
    assert_eq!(prediction.applied(), 0);
    assert_eq!(prediction.sample(), start);
    let invalid = PlayerInput {
        forward: 2.,
        ..gas()
    };
    assert_eq!(
        prediction.replay(&map, &VecDeque::from([(41, invalid)])),
        Err(Pause::Drive(DriveError::InvalidInput))
    );
    assert_eq!(prediction.applied(), 0);
    assert_eq!(prediction.sample(), start);
    let invalid_neighbor = frame(local, &[], vec![player(2, [9., -0.5, 1.])], vec![]);
    let mut blocked = Prediction::new(&invalid_neighbor, 1, body(local)).unwrap();
    assert_eq!(
        blocked.step(&map, gas()),
        Err(Pause::Drive(DriveError::InvalidNeighbor))
    );
    assert_eq!(blocked.applied(), 0);
    assert_eq!(blocked.sample(), start);

    // One revision earlier the same trial could commit, so wait for terrain.
    let mut movable = local;
    movable.target.revision -= 1;
    let mut last = solo(movable);
    let parked = last.sample();
    assert_eq!(last.step(&map, gas()), Err(Pause::Unknown));
    assert_eq!(last.applied(), 0);
    assert_eq!(last.sample(), parked);
    assert_eq!(last.replay(&map, &pending), Err(Pause::Unknown));
    assert_eq!(last.applied(), 0);
    assert_eq!(last.sample(), parked);
    fill(&mut map, -16);
    let known = Neighborhood {
        map: &map,
        actors: &[],
        vehicles: &[],
    };
    let accepted = drive::step(&known, parked.state, assembly, gas()).unwrap();
    assert_eq!(accepted.stop, None);
    assert_eq!(accepted.state.speed_mm_s(), 150);
    assert!(accepted.state.pose.bounds().min[2] < 0.);
    assert_eq!(last.replay(&map, &pending), Ok(()));
    assert_eq!(last.applied(), 2);
    let end = last.sample();
    assert_eq!(end.state, DriveState::parked(accepted.state.pose));
    assert_eq!(end.predicted_revision(), MAX_REVISION - 1);
    assert_eq!(end.state.speed_mm_s(), 0);
    assert_eq!(end.body.position, end.state.pose.driver_feet());
    assert_eq!(end.body.velocity, [0.; 3]);
    assert_eq!(end.view(), [later.yaw, later.pitch]);
    assert_eq!(end.row.validated_assembly(), Some(assembly));
    assert_eq!(pending, before);
}
