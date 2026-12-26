use super::*;
use exa_protocol::ROAD_STEP;
use exa_simulation::vehicle::interaction::Site;

fn place(s: &PreparedScene, map: &Grid) -> Option<Placement> {
    s.preview(map, FEET, 0., -(EYE_HEIGHT / 3.).atan())?
        .frame_placement()
}

#[test]
fn negative_seam_and_heading_match_shared_placement_and_request() {
    let map = road();
    let s = scene(vec![], vec![], vec![]);
    let pitch = -(EYE_HEIGHT / 3.).atan();
    let near = Neighborhood {
        map: &map,
        actors: &[],
        vehicles: &[],
    };
    for yaw in [0., FRAC_PI_2, -FRAC_PI_2, PI] {
        let feet = [-0.5 - 3. * yaw.sin(), 4., -0.5 + 3. * yaw.cos()];
        let preview = s
            .preview(&map, feet, yaw, pitch)
            .unwrap()
            .frame_placement()
            .unwrap();
        assert_eq!(preview.ground, [-1, 3, -1]);
        assert_eq!(preview.pose, VehiclePose::new(CENTER, yaw).unwrap());
        assert_eq!(near.frame_placement(feet, yaw, pitch), Ok(preview));
        let request = VehicleRequest {
            player_id: 1,
            generation: 4,
            request_id: 9,
            yaw,
            pitch,
            action: VehicleAction::PlaceFrame {
                ground: preview.ground,
                source: 35,
                inventory_revision: 12,
            },
        };
        let intent = near
            .resolve_vehicle(feet, &request.interaction().unwrap(), None)
            .unwrap();
        assert!(matches!(intent, Intent::Service { site: Site::Place(p), .. } if p == preview));
    }
    for (feet, angle) in [
        ([0., 4., 2.5], pitch),
        (FEET, 0.),
        ([-0.5, 4., 0.5], -EYE_HEIGHT.atan()),
    ] {
        assert_eq!(
            s.preview(&map, feet, 0., angle).unwrap().frame_placement(),
            None
        );
    }
}

#[test]
fn step_settles_to_highest_tread_and_rejects_unknown_or_missing_support() {
    let s = scene(vec![], vec![], vec![]);
    let mut map = road();
    for x in -2..=0 {
        map.set([x, 4, -1], ROAD_STEP + 2);
        for z in -6..=-2 {
            map.set([x, 4, z], PLANK);
        }
    }
    let pitch = -((EYE_HEIGHT - 0.5) / 3.25).atan();
    let step = s
        .preview(&map, FEET, 0., pitch)
        .unwrap()
        .frame_placement()
        .unwrap();
    assert_eq!(step.ground, [-1, 4, -1]);
    assert_eq!(step.pose.position(), [-0.5, 5., -0.5]);
    let mut map = road();
    assert!(place(&s, &map).is_some());
    map.set([-2, 3, -1], AIR);
    assert_eq!(place(&s, &map), None);
    map.set([-2, 3, -1], PLANK);
    assert!(place(&s, &map).is_some());
    map.unload_column([0, -1]);
    assert_eq!(place(&s, &map), None);
}

#[test]
fn actors_block_the_ray_or_footprint_and_driver_clearance_is_reserved() {
    let mut map = road();
    for id in [2, ZOMBIE] {
        let s = scene(vec![], vec![], vec![actor(id, [-0.5, 4., 1.7])]);
        assert_eq!(place(&s, &map), None);
    }
    let at = [0.35, 4., -0.5];
    let s = scene(vec![], vec![person(2, at)], vec![]);
    assert_eq!(place(&s, &map), None);
    let s = scene(vec![car(1, [0.85, 4., -0.5])], vec![], vec![]);
    assert_eq!(place(&s, &map), None);
    let s = scene(vec![], vec![], vec![]);
    map.set([-1, 6, -1], STONE);
    assert_eq!(place(&s, &map), None);
    map.set([-1, 6, -1], AIR);
    assert!(place(&s, &map).is_some());
    pipe(&mut map, [-1, 4, -2]);
    assert_eq!(place(&s, &map), None);
}

#[test]
fn seat_alone_blocks_placement_on_the_other_side() {
    let map = road();
    let feet = [-0.5, 6.25 - EYE_HEIGHT, 3.4];
    let pitch = -0.5_f32.asin();
    let mut v = car(3, [-0.5, 3.5, 2.25]);
    v.yaw = FRAC_PI_2;
    for driver in [None, Some(DRIVER)] {
        v.driver = driver;
        let s = scene(vec![v], vec![], vec![]);
        assert_eq!(
            s.preview(&map, feet, 0., pitch)
                .unwrap()
                .frame_placement()
                .is_some(),
            driver.is_none()
        );
    }
}
