use super::*;

#[test]
fn seat_requires_live_matching_feet_and_gaze_even_for_a_distant_car() {
    let v = car(1, [205., 4., 6.], Some(2));
    let scene = rows(vec![v], vec![]);
    let driver = seated(v);
    let prepare =
        |actor| PreparedScene::new(Survival, 1, HERE, &[player(1, HERE), actor], scene.clone());
    for hp in [1, 100] {
        assert!(prepare(Actor3d {
            hp,
            ..driver.clone()
        })
        .is_ok());
    }
    for change in [
        |a: &mut Actor3d| a.position[1] += 0.01,
        |a: &mut Actor3d| a.yaw = 0.,
        |a: &mut Actor3d| a.hp = 0,
        |a: &mut Actor3d| a.hp = 101,
        |a: &mut Actor3d| a.kind = 1,
        |a: &mut Actor3d| a.id = 3,
    ] {
        let mut bad = driver.clone();
        change(&mut bad);
        assert!(prepare(bad).is_err());
    }
    let frame = [player(1, HERE), driver.clone()];
    assert_eq!(
        PreparedScene::new(Survival, 2, HERE, &frame, scene.clone()).unwrap_err(),
        Error::Receiver
    );
    let mut off = driver;
    off.position[0] += 0.01;
    assert_eq!(
        PreparedScene::new(Survival, 2, off.position, &[off], scene.clone()).unwrap_err(),
        Error::Seat(2)
    );
    assert_eq!(
        PreparedScene::new(Survival, 2, HERE, &[], scene).unwrap_err(),
        Error::Public(frontier::Error::MissingDriverActor)
    );
}

#[test]
fn typed_rows_check_assembly_order_and_view_before_geometry() {
    let v = car(1, HERE, Some(2));
    for change in [
        |row: &mut VehicleSnapshot| row.driver.as_mut().unwrap().pitch = 1.51,
        |row: &mut VehicleSnapshot| row.driver.as_mut().unwrap().yaw = f32::INFINITY,
        |row: &mut VehicleSnapshot| row.yaw = 7.,
        |row: &mut VehicleSnapshot| row.driver.as_mut().unwrap().player_id = FIRST_NPC,
        |row: &mut VehicleSnapshot| row.durability[2] = Some(0),
        |row: &mut VehicleSnapshot| {
            row.durability[1] = Some(0);
            row.speed_mm_s = 1;
        },
    ] {
        let mut bad = v;
        change(&mut bad);
        assert_eq!(
            PublicScene::new(vec![bad], vec![]),
            Err(frontier::Error::InvalidVehicle)
        );
    }
    assert_eq!(
        PublicScene::new(vec![v, v], vec![]),
        Err(frontier::Error::VehicleOrder)
    );
    assert_eq!(
        PublicScene::new(vec![v, car(2, [22., 4., 6.], Some(2))], vec![]),
        Err(frontier::Error::DuplicateDriver)
    );
}

#[test]
fn drive_limits_and_full_height_of_seated_player_are_checked() {
    let prepare = |v| {
        let a = seated(v);
        PreparedScene::new(Survival, 2, a.position, &[a], rows(vec![v], vec![]))
    };
    let mut v = car(7, HERE, Some(2));
    for speed in [-drive::REVERSE_MM_S, drive::BOOST_MM_S] {
        v.speed_mm_s = speed;
        assert!(prepare(v).is_ok());
    }
    for speed in [-drive::REVERSE_MM_S - 1, drive::BOOST_MM_S + 1] {
        v.speed_mm_s = speed;
        assert_eq!(prepare(v).unwrap_err(), Error::Speed(7));
    }
    v.speed_mm_s = 0;
    v.anchor[1] = WORLD_HEIGHT as f32 - exa_simulation::HEIGHT - DRIVER_FLOOR;
    assert!(prepare(v).is_ok());
    v.anchor[1] += 0.1;
    assert_eq!(prepare(v).unwrap_err(), Error::Occupancy);
    v.driver = None;
    assert!(PreparedScene::new(Survival, 1, HERE, &[], rows(vec![v], vec![])).is_ok());
    v.anchor[1] = WORLD_HEIGHT as f32 - 1.;
    assert_eq!(
        PreparedScene::new(Survival, 1, HERE, &[], rows(vec![v], vec![])).unwrap_err(),
        Error::Pose(7)
    );
}

#[test]
fn penultimate_revision_preserves_a_stopped_driver_even_with_a_broken_axle() {
    let mut v = car(7, [5., 4., 6.], Some(2));
    let actors = [player(1, HERE), seated(v)];
    let prepare = |row| PreparedScene::new(Survival, 1, HERE, &actors, rows(vec![row], vec![]));
    v.target.revision = i64::MAX as u64 - 1;
    for front in [100, 0] {
        v.durability[0] = Some(front);
        let frame = prepare(v).unwrap();
        let (row, state) = frame.driven_by(2).unwrap();
        assert_eq!(row, &v);
        assert_eq!(state, DriveState::parked(state.pose));
        assert_eq!(frame.obstacles().vehicles.boxes().len(), 2);
        assert!(frame.walkers().is_empty());
    }
    v.durability[0] = Some(100);
    for speed in [-1, 1] {
        v.speed_mm_s = speed;
        v.target.revision = i64::MAX as u64 - 2;
        assert!(prepare(v).is_ok());
        v.target.revision += 1;
        assert_eq!(prepare(v).unwrap_err(), Error::Revision(7));
    }
}

#[test]
fn final_revision_allows_only_an_empty_parked_vehicle() {
    let mut v = car(7, [5., 4., 6.], Some(2));
    v.target.revision = i64::MAX as u64;
    let actors = [player(1, HERE), seated(v)];
    assert_eq!(
        PreparedScene::new(Survival, 1, HERE, &actors, rows(vec![v], vec![])).unwrap_err(),
        Error::Revision(7)
    );
    v.driver = None;
    let frame = PreparedScene::new(Survival, 1, HERE, &actors[..1], rows(vec![v], vec![])).unwrap();
    assert_eq!(frame.vehicle(7).unwrap().0, &v);
    assert_eq!(frame.obstacles().vehicles.boxes().len(), 1);
    assert!(frame.driven_by(2).is_none());
}

#[test]
fn resident_must_fit_home_and_ceiling_and_be_near() {
    for p in [
        [0.1, 4., 2.],
        [2., 4., 15.9],
        [2., WORLD_HEIGHT as f32 - 1., 2.],
    ] {
        let row = resident(1, p);
        assert_eq!(
            PreparedScene::new(Survival, 1, HERE, &[], rows(vec![], vec![row])).unwrap_err(),
            Error::Resident(row.id)
        );
    }
    let mut r = resident(2, [64.5, 4., 4.]);
    assert_eq!(
        PreparedScene::new(Survival, 1, HERE, &[], rows(vec![], vec![r])).unwrap_err(),
        Error::Public(frontier::Error::DistantResident)
    );
    r.position = HERE;
    assert_eq!(
        PublicScene::new(vec![], vec![r]),
        Err(frontier::Error::InvalidResident)
    );
}

#[test]
fn actor_namespaces_order_bounds_and_horizontal_sync() {
    let prepare =
        |actors: &[Actor3d]| PreparedScene::new(Survival, 1, HERE, actors, PublicScene::default());
    for id in [0, FIRST_NPC] {
        assert_eq!(
            PreparedScene::new(Survival, id, HERE, &[], PublicScene::default()).unwrap_err(),
            Error::Receiver
        );
    }
    let a = player(1, HERE);
    let b = zombie(u32::MAX, [58., -0.5, 54.]);
    assert!(prepare(&[a.clone(), b.clone()]).is_ok());
    for frame in [
        vec![b.clone(), a.clone()],
        vec![a.clone(), a],
        vec![b.clone(), b],
    ] {
        assert_eq!(prepare(&frame).unwrap_err(), Error::ActorOrder);
    }
    for actor in [
        zombie(3, HERE),
        player(FIRST_NPC, HERE),
        player(0, HERE),
        player(3, [f32::NAN, 4., 5.]),
        player(2, [WORLD_LIMIT as f32, 4., 5.]),
        Actor3d {
            yaw: 7.,
            ..player(2, HERE)
        },
        Actor3d {
            max_hp: 99,
            ..player(2, HERE)
        },
        Actor3d {
            hp: 0,
            ..zombie(FIRST_NPC, HERE)
        },
        Actor3d {
            hp: 31,
            ..zombie(FIRST_NPC, HERE)
        },
        zombie(FIRST_NPC, [58.01, 4., 6.]),
    ] {
        let id = actor.id;
        assert_eq!(prepare(&[actor]).unwrap_err(), Error::Actor(id));
    }
}

#[test]
fn bounded_frame_accepts_both_exact_budgets_and_never_truncates() {
    // Synthetic density only. No global support or pairwise overlap claim.
    let mut residents = Vec::new();
    for faction in [1, 2] {
        for x in -3..=3 {
            for z in -3..=3 {
                residents.push(resident(
                    faction,
                    [
                        (x * CHUNK_EDGE) as f32 + 2. * f32::from(faction),
                        24.,
                        (z * CHUNK_EDGE) as f32 + 2.,
                    ],
                ));
            }
        }
    }
    assert_eq!(residents.len(), MAX_RESIDENTS);
    let cars = (0..MAX_VEHICLES)
        .map(|i| {
            car(
                i as u64 + 1,
                [
                    (i % 32) as f32 * 3. - 46.5,
                    32. + (i / 1024) as f32 * 4.,
                    ((i / 32) % 32) as f32 * 3. - 46.5,
                ],
                None,
            )
        })
        .collect();
    let scene = rows(cars, residents);
    let mut actors: Vec<_> = (1..=16).map(|id| player(id, HERE)).collect();
    actors.extend((0..10_000 - MAX_RESIDENTS).map(|i| zombie(FIRST_NPC + i as u32, HERE)));
    let prepared = PreparedScene::new(Survival, 1, HERE, &actors, scene.clone()).unwrap();
    assert_eq!(prepared.obstacles().vehicles.boxes().len(), MAX_VEHICLES);
    assert_eq!(prepared.obstacles().residents.len(), MAX_RESIDENTS);
    assert_eq!(prepared.walkers().len(), 15 + 10_000 - MAX_RESIDENTS);
    assert_eq!(
        PreparedScene::new(Survival, 17, HERE, &actors, scene.clone()).unwrap_err(),
        Error::Capacity
    );
    actors.push(zombie(u32::MAX, HERE));
    assert_eq!(
        PreparedScene::new(Survival, 1, HERE, &actors, scene).unwrap_err(),
        Error::Capacity
    );
    let players: Vec<_> = (1..=17).map(|id| player(id, HERE)).collect();
    assert_eq!(
        PreparedScene::new(Survival, 1, HERE, &players, PublicScene::default()).unwrap_err(),
        Error::Capacity
    );
    let oversized = vec![player(1, HERE); 10_017];
    assert_eq!(
        PreparedScene::new(Survival, 1, HERE, &oversized, PublicScene::default()).unwrap_err(),
        Error::Capacity
    );
}
