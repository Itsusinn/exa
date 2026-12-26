use super::*;

#[test]
fn local_boxes_match_full_scan_across_seams_and_above_the_chassis() {
    use exa_simulation::equipment::CollisionBox;

    for yaw in [0., 0.5, FRAC_PI_2, -2.5] {
        let mut occupied = car(3, [-16.125, 4., 0.125]);
        occupied.yaw = yaw;
        occupied.driver = Some(DRIVER);
        let parked = car(1, CENTER);
        let duplicate = car(2, CENTER);
        let far = car(4, [42., 4., -36.]);
        let s = scene(vec![parked, duplicate, occupied, far], vec![], vec![]);
        let chassis = VehiclePose::new(occupied.anchor, yaw).unwrap().bounds();
        let corner = CollisionBox {
            min: [chassis.max[0] - 0.05, 4., 0.],
            max: [chassis.max[0] + 0.05, 5., 1.],
        };
        let driver = CollisionBox {
            min: [-16., chassis.max[1], 0.],
            max: [-15., 6., 1.],
        };
        for area in [corner, driver, neighbor_bounds(CENTER)] {
            let expected: Vec<_> = s.other_boxes(1).filter(|b| area.overlaps(b)).collect();
            assert_eq!(expected.len(), 1);
            assert_eq!(s.other_boxes_in(1, area).collect::<Vec<_>>(), expected);
        }
        assert_eq!(s.other_boxes_in(3, driver).count(), 0);
    }
}

#[test]
fn exact_key_matches_shared_inspect_and_operator_is_restored_for_check() {
    let map = road();
    let v = car(8, CENTER);
    let pose = VehiclePose::new(CENTER, 0.).unwrap();
    let s = scene(vec![v], vec![], vec![]);
    for (feet, pitch, clear) in [(FEET, -0.25, true), ([-0.5, 4., 0.7], -0.75, false)] {
        let query = s.preview(&map, feet, 0., pitch).unwrap();
        let request = VehicleRequest {
            player_id: 1,
            generation: 4,
            request_id: 9,
            yaw: 0.,
            pitch,
            action: VehicleAction::Inspect { id: v.target.id },
        };
        let near = Neighborhood {
            map: &map,
            actors: &[],
            vehicles: &[],
        };
        assert_eq!(
            near.resolve_vehicle(
                feet,
                &request.interaction().unwrap(),
                Some((v.target, pose))
            ),
            Ok(Intent::Inspect(v.target))
        );
        let complete = Neighborhood {
            actors: &[feet],
            ..near
        };
        assert_eq!(complete.check(pose, false).is_ok(), clear);
        assert_eq!(
            query.target(4, 9),
            clear.then_some(Target::Vehicle(v.target))
        );
        assert_eq!(query.target(0, 9), None);
        assert_eq!(query.target(4, 0), None);
    }
    assert_eq!(s.rows().vehicle(v.target.id), Some(&v));
    assert_eq!(aim(&s, &map, 0.), None);
}

#[test]
fn nearest_car_wins_unless_blocked_no_fallback_through_it() {
    let mut map = road();
    let far = car(1, [-0.5, 4., -2.25]);
    let mut near = car(20, [-0.5, 4., 0.25]);
    let both = scene(vec![far, near], vec![], vec![]);
    assert_eq!(aim(&both, &map, -0.25), Some(Target::Vehicle(near.target)));
    map.set([-2, 3, 1], AIR);
    assert_eq!(aim(&both, &map, -0.25), None);
    assert_eq!(
        aim(&scene(vec![far], vec![], vec![]), &map, -0.25),
        Some(Target::Vehicle(far.target))
    );
    map.set([-2, 3, 1], PLANK);
    near.driver = Some(DRIVER);
    for speed in [0, 1200] {
        near.speed_mm_s = speed;
        let blocked = scene(vec![far, near], vec![], vec![]);
        assert_eq!(aim(&blocked, &map, -0.25), None);
    }
}

#[test]
fn only_seat_intersects_high_ray_to_a_parked_car() {
    let map = road();
    let rear = car(1, [-0.5, 4., -1.5]);
    let mut front = car(2, [-0.5, 4., 1.5]);
    front.yaw = FRAC_PI_2;
    let empty = scene(vec![rear, front], vec![], vec![]);
    assert_eq!(aim(&empty, &map, -0.16), Some(Target::Vehicle(rear.target)));
    front.driver = Some(DRIVER);
    let occupied = scene(vec![rear, front], vec![], vec![]);
    assert_eq!(aim(&occupied, &map, -0.16), None);
}

#[test]
fn rotated_empty_corner_is_not_selectable_but_reserves_space_on_the_ray() {
    let map = road();
    let rear = car(1, [-0.5, 4., -1.95]);
    let mut front = car(2, [0.7, 4., 0.7]);
    front.yaw = std::f32::consts::FRAC_PI_4;
    let pose = VehiclePose::new(front.anchor, front.yaw).unwrap();
    let pitch = -0.12_f32;
    let eye = [FEET[0], FEET[1] + EYE_HEIGHT, FEET[2]];
    assert!(ray_box(eye, [0., pitch.sin(), -pitch.cos()], pose.bounds()).is_some());
    assert_eq!(pose.ray_distance(FEET, 0., pitch), None);
    let alone = scene(vec![rear], vec![], vec![]);
    assert_eq!(aim(&alone, &map, pitch), Some(Target::Vehicle(rear.target)));
    let both = scene(vec![rear, front], vec![], vec![]);
    assert_eq!(aim(&both, &map, pitch), None);
}

#[test]
fn tied_surfaces_and_off_ray_footprint_conflicts_fail_closed() {
    let map = road();
    let v = car(1, CENTER);
    for x in [-0.5, 0.85, 1.] {
        let other = car(2, [x, 4., -0.5]);
        let s = scene(vec![v, other], vec![], vec![]);
        assert_eq!(aim(&s, &map, -0.25).is_some(), x == 1.);
    }
    let r = person(2, [0.35, 4., -0.5]);
    let blocked = scene(vec![v], vec![r], vec![]);
    assert_eq!(aim(&blocked, &map, -0.25), None);
}

#[test]
fn missing_side_support_and_live_ray_obstacles_invalidate_the_same_row() {
    let v = car(5, CENTER);
    let s = scene(vec![v], vec![], vec![]);
    let mut map = road();
    assert!(aim(&s, &map, -0.25).is_some());
    map.unload_column([0, -1]);
    assert_eq!(aim(&s, &map, -0.25), None);
    let mut map = road();
    map.set([-1, 5, 1], STONE);
    assert_eq!(aim(&s, &map, -0.25), None);
    map.set([-1, 5, 1], AIR);
    assert!(aim(&s, &map, -0.25).is_some());
    pipe(&mut map, [-1, 5, 1]);
    assert_eq!(aim(&s, &map, -0.25), None);
    let side = s.preview(&map, [-0.3, 4., 2.5], 0., -0.25).unwrap();
    assert_eq!(side.target(4, 9), Some(Target::Vehicle(v.target)));
}
