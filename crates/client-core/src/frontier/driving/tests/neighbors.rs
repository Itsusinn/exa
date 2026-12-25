use super::*;

#[test]
fn dense_local_group_keeps_the_last_blocker_in_actor_order() {
    let local = car(0);
    let actors = (0..160)
        .map(|n| {
            let position = if n == 159 {
                [8., 4., 9. - 1.393]
            } else {
                [1. + (n % 8) as f32 * 0.6, 4., 1. + (n / 8) as f32 * 0.6]
            };
            Actor3d {
                kind: 1,
                hp: 30,
                max_hp: 30,
                ..player((1 << 31) + n, position)
            }
        })
        .collect();
    let scene = frame(local, &[], actors, vec![]);
    let mut prediction = Prediction::new(&scene, 1, body(local)).unwrap();
    assert_eq!(prediction.actors.len(), 160);
    assert_eq!(
        prediction.step(&road(), gas()),
        Ok(Some(Stop::Blocked(Blocked::Actor)))
    );
}

fn other(anchor: Feet, occupied: bool) -> VehicleSnapshot {
    let mut row = car(0);
    row.target.id = 22;
    row.anchor = anchor;
    row.driver = occupied.then_some(Driver {
        player_id: 2,
        yaw: -0.3,
        pitch: 0.,
    });
    row
}

#[test]
fn only_receiver_can_bind_and_entire_authoritative_body_must_match() {
    let local = car(3_000);
    let remote = other([80., 4., 8.], true);
    let scene = frame(local, &[remote], vec![], vec![]);
    assert_eq!(
        Prediction::new(&scene, 2, body(remote)).unwrap_err(),
        BindError::WrongReceiver
    );
    let correct = body(local);
    for bad in [
        Body {
            grounded: true,
            ..correct
        },
        Body {
            velocity: [0.; 3],
            ..correct
        },
        Body {
            position: body(remote).position,
            ..correct
        },
    ] {
        assert_eq!(
            Prediction::new(&scene, 1, bad).unwrap_err(),
            BindError::BodyMismatch
        );
    }
    let walking = PreparedScene::new(
        GameMode::Survival,
        1,
        correct.position,
        &[player(1, correct.position)],
        PublicScene::default(),
    )
    .unwrap();
    assert_eq!(
        Prediction::new(&walking, 1, correct).unwrap_err(),
        BindError::NotDriving
    );
}

#[test]
fn occupied_peer_has_two_boxes_and_parked_peer_one_without_driver_duplicates() {
    let local = car(0);
    let map = road();
    for occupied in [false, true] {
        let peer = other([8., 4., 9. - 2.203], occupied);
        let scene = frame(local, &[peer], vec![], vec![]);
        let mut prediction = Prediction::new(&scene, 1, body(local)).unwrap();
        assert!(prediction.actors.is_empty());
        let pose = VehiclePose::new(peer.anchor, peer.yaw).unwrap();
        assert_eq!(
            prediction.vehicles,
            pose.occupancy(occupied).collect::<Vec<_>>()
        );
        assert_eq!(
            prediction.step(&map, gas()),
            Ok(Some(Stop::Blocked(Blocked::Vehicle)))
        );
        assert_eq!(prediction.sample().predicted_revision(), 7);
    }
}

#[test]
fn remote_drivers_head_alone_can_reject_the_sweep() {
    // Geometry fixture on different levels. Peer chassis top 3.75 < 4,
    // seated head 4.55 > 4. No support for other cars is inferred here.
    let local = car(0);
    for occupied in [false, true] {
        let peer = other([8., 2.5, 9. - 1.393], occupied);
        let scene = frame(local, &[peer], vec![], vec![]);
        let mut prediction = Prediction::new(&scene, 1, body(local)).unwrap();
        assert_eq!(
            prediction.step(&road(), gas()),
            Ok(occupied.then_some(Stop::Blocked(Blocked::Vehicle)))
        );
    }
}

#[test]
fn walker_zombie_and_resident_each_stop_the_car_without_damage() {
    let local = car(0);
    let p = [8., 4., 9. - 1.393];
    let zombie = Actor3d {
        kind: 1,
        hp: 30,
        max_hp: 30,
        ..player(1 << 31, p)
    };
    let resident = Resident {
        id: 0x8280_0800,
        faction: 1,
        position: p,
        yaw: 0.,
        greeting: false,
    };
    for (actors, residents) in [
        (vec![player(2, p)], vec![]),
        (vec![zombie], vec![]),
        (vec![], vec![resident]),
    ] {
        let scene = frame(local, &[], actors, residents);
        let mut prediction = Prediction::new(&scene, 1, body(local)).unwrap();
        assert_eq!(prediction.actors, [p]);
        assert_eq!(
            prediction.step(&road(), gas()),
            Ok(Some(Stop::Blocked(Blocked::Actor)))
        );
        assert_eq!(prediction.sample().durability(), local.durability);
        assert_eq!(prediction.sample().body, body(local));
    }
}

#[test]
fn distant_fall_and_dead_player_do_not_block_but_last_sweep_is_covered() {
    let local = car(drive::BOOST_MM_S);
    let remote = other([200., 4., 8.], true);
    let falling = player(3, [200., -0.5, 8.]);
    assert!(!exa_protocol::valid_position(falling.position));
    let dead = Actor3d {
        hp: 0,
        ..player(4, local.anchor)
    };
    // The nose is at z=2.65 after 15 steps and z=2.30 after 16.
    let ahead = [8., 4., 2.2];
    let scene = frame(
        local,
        &[remote],
        vec![falling, dead, player(5, ahead)],
        vec![],
    );
    let mut prediction = Prediction::new(&scene, 1, body(local)).unwrap();
    assert_eq!(prediction.actors, [ahead]);
    assert!(prediction.vehicles.is_empty());
    let map = road();
    for _ in 1..MAX_PENDING_INPUTS {
        assert_eq!(prediction.step(&map, gas()), Ok(None));
    }
    assert_eq!(
        prediction.step(&map, gas()),
        Ok(Some(Stop::Blocked(Blocked::Actor)))
    );
    assert_eq!(prediction.sample().state.speed_mm_s(), 0);
    assert_eq!(
        prediction.sample().fuel_millijoules(),
        local.fuel_millijoules - 15 * 105_000
    );
}
