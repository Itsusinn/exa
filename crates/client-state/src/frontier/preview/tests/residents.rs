use super::*;

#[test]
fn both_factions_use_sight_and_predicted_feet_independent_of_greeting() {
    let map = road();
    for faction in [1, 2] {
        let r = person(faction, CENTER);
        let s = scene(vec![], vec![r], vec![]);
        assert_eq!(s.rows().resident(r.id), Some(&r));
        for (feet, yaw, pitch, expected) in [
            (FEET, 0., 0., true),
            (FEET, PI, 0., false),
            (FEET, TAU, -0.5, true),
            (FEET, 0., 0.2, false),
            ([-0.5, 4., 2.503], 0., 0., true),
            ([-0.5, 4., 2.505], 0., 0., false),
        ] {
            let players = [(1, feet)];
            let sight = Sight::new(&map, CENTER, &players, &[], &[]).unwrap();
            assert_eq!(
                sight.visible(1) && sight.target_distance(1, yaw, pitch).is_some(),
                expected
            );
            assert_eq!(
                s.preview(&map, feet, yaw, pitch).unwrap().target(4, 9),
                expected.then_some(Target::Resident(r.id))
            );
        }
    }
}

#[test]
fn nearest_of_two_residents_wins_and_equal_contact_is_ambiguous() {
    let map = road();
    let far = person(1, CENTER);
    let near = person(2, [-0.5, 4., 1.]);
    let s = scene(vec![], vec![far, near], vec![]);
    assert_eq!(aim(&s, &map, 0.), Some(Target::Resident(near.id)));
    let tie = scene(vec![], vec![far, person(2, CENTER)], vec![]);
    assert_eq!(aim(&tie, &map, 0.), None);
}

#[test]
fn unoccupied_chassis_below_sight_and_occupied_seat_across_sight() {
    let map = road();
    let r = person(1, CENTER);
    let mut v = car(2, [-0.5, 4., 1.]);
    v.yaw = FRAC_PI_2;
    let empty = scene(vec![v], vec![r], vec![]);
    assert_eq!(aim(&empty, &map, 0.), Some(Target::Resident(r.id)));
    assert_eq!(aim(&empty, &map, -0.4), Some(Target::Vehicle(v.target)));
    v.driver = Some(DRIVER);
    let occupied = scene(vec![v], vec![r], vec![]);
    assert!(occupied.walkers().is_empty());
    assert_eq!(aim(&occupied, &map, 0.), None);
    assert_eq!(aim(&occupied, &map, -0.4), None);
}

#[test]
fn precise_device_gap_and_terrain_on_either_ray() {
    let mut map = road();
    let s = scene(vec![], vec![person(1, CENTER)], vec![]);
    pipe(&mut map, [-1, 5, 1]);
    assert_eq!(aim(&s, &map, 0.), None);
    let gap = person(2, [-0.3, 4., -0.5]);
    let side = scene(vec![], vec![gap], vec![]);
    assert_eq!(
        side.preview(&map, [-0.3, 4., 2.5], 0., 0.)
            .unwrap()
            .target(4, 9),
        Some(Target::Resident(gap.id))
    );

    let mut map = road();
    map.set([-1, 4, 0], STONE);
    assert!(aim(&s, &map, 0.).is_some());
    assert_eq!(aim(&s, &map, -0.43), None);
    map.set([-1, 4, 0], AIR);
    assert!(aim(&s, &map, -0.43).is_some());
    map.set([-1, 5, 0], STONE);
    assert_eq!(aim(&s, &map, -0.43), None);
    map.set([-1, 5, 0], AIR);
    assert!(aim(&s, &map, 0.).is_some());
    map.unload_column([-1, -1]);
    assert_eq!(aim(&s, &map, 0.), None);
}

#[test]
fn missing_section_below_visible_resident_is_not_solid_support() {
    let mut map = Grid::unknown();
    for z in [-16, 0] {
        assert!(map.apply_chunk([-16, 16, z], &[AIR; 4096]));
    }
    let feet = [-0.5, 16., 2.5];
    let r = person(1, [-0.5, 16., -0.5]);
    let s = scene(vec![], vec![r], vec![actor(1, feet)]);
    let floor = [-1, 15, -1];
    assert_eq!(map.get(floor), 255);
    assert!(map.solid(floor));
    let players = [(1, feet)];
    let sight = Sight::new(&map, r.position, &players, &[], &[]).unwrap();
    assert!(sight.target_distance(1, 0., 0.).is_some());
    assert_eq!(s.preview(&map, feet, 0., 0.).unwrap().target(4, 9), None);
    assert!(map.apply_chunk([-16, 0, -16], &[AIR; 4096]));
    assert_eq!(s.preview(&map, feet, 0., 0.).unwrap().target(4, 9), None);
    map.set(floor, PLANK);
    assert_eq!(
        s.preview(&map, feet, 0., 0.).unwrap().target(4, 9),
        Some(Target::Resident(r.id))
    );
}

#[test]
fn exclude_only_target_and_reject_overflow_without_truncating() {
    let map = road();
    let r = person(1, CENTER);
    for (count, x, clear) in [
        (LOCAL_LIMIT, 2., true),
        (LOCAL_LIMIT + 1, 2., false),
        (LOCAL_LIMIT + 1, 10., true),
    ] {
        let zombies = (0..count)
            .map(|i| actor(ZOMBIE + i as u32, [x, 4., 1.]))
            .collect();
        let s = scene(vec![], vec![r], zombies);
        assert_eq!(aim(&s, &map, 0.).is_some(), clear);
    }
    // A body behind the eye ray can still overlap the target's back.
    let s = scene(vec![], vec![r], vec![actor(2, [-0.5, 4., -1.])]);
    assert_eq!(aim(&s, &map, 0.), None);
}
