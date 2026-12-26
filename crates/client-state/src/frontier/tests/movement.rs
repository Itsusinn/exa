use super::*;
use exa_protocol::{Body, PlayerInput, AIR, GRAVEL};
use exa_simulation::{grid::Grid, overlaps_grid, step_player_with_frontier, Mobility, RADIUS};

const CENTER: Feet = [4.5, 4., 1.5];

fn road(known: bool) -> Grid {
    let mut grid = Grid::unknown();
    let mut blocks = [AIR; 4096];
    blocks[3 * 256..4 * 256].fill(GRAVEL);
    assert!(grid.apply_chunk([0, 0, 0], &blocks));
    if known {
        assert!(grid.apply_chunk([0, 0, -16], &blocks));
    }
    grid
}

// Compare the same shared controller with two independently supplied sets of
// obstacles on every step. No Client3d call site or prediction is involved.
fn travel(known: bool, vehicle: Option<VehicleSnapshot>, patrol: bool, flying: bool) -> f32 {
    let grid = road(known);
    let mut actual = Body {
        position: [4.5, if flying { 5.5 } else { 4.001 }, 4.5],
        grounded: !flying,
        ..Body::default()
    };
    let mut expected = actual;
    let mut actors = vec![player(1, actual.position)];
    if let Some(v) = vehicle.filter(|v| v.driver.is_some()) {
        actors.push(seated(v));
    }
    let scene = rows(
        vehicle.into_iter().collect(),
        patrol.then(|| resident(1, CENTER)).into_iter().collect(),
    );
    let prepared = PreparedScene::new(Survival, 1, actual.position, &actors, scene).unwrap();
    let manual = VehicleObstacles::new(
        vehicle.map(|v| (VehiclePose::new(v.anchor, 0.).unwrap(), v.driver.is_some())),
    )
    .unwrap();
    let residents = [CENTER];
    let control = FrontierObstacles {
        vehicles: &manual,
        residents: if patrol { &residents } else { &[] },
    };
    let input = PlayerInput {
        forward: 1.,
        ..PlayerInput::default()
    };
    for tick in 0..48 {
        step_player_with_frontier(
            &mut actual,
            input,
            flying,
            &grid,
            prepared.walkers(),
            Mobility::default(),
            prepared.obstacles(),
        );
        step_player_with_frontier(
            &mut expected,
            input,
            flying,
            &grid,
            &[],
            Mobility::default(),
            control,
        );
        assert_eq!(actual, expected, "tick {tick}");
        assert!(!overlaps_grid(actual.position, &grid));
        assert!(!manual.overlaps_actor(actual.position));
    }
    actual.position[2]
}

fn near(z: f32, expected: f32) {
    assert!((z - expected).abs() < 0.006, "{z} vs {expected}");
}

#[test]
fn walking_stops_at_chassis_resident_or_unknown_column() {
    assert!(travel(true, None, false, false) < -1.);
    let parked = car(1, CENTER, None);
    let pose = VehiclePose::new(CENTER, 0.).unwrap();
    near(
        travel(true, Some(parked), false, false),
        pose.bounds().max[2] + RADIUS,
    );
    near(travel(true, None, true, false), CENTER[2] + 2. * RADIUS);
    // The public car behind the seam is valid even while its terrain is
    // missing. It must not grant permission to walk into the unknown column.
    let beyond = car(2, [4.5, 4., -4.], None);
    near(travel(false, Some(beyond), false, false), RADIUS);
}

#[test]
fn above_the_chassis_only_an_actual_driver_blocks() {
    let empty = travel(true, Some(car(1, CENTER, None)), false, true);
    let occupied = travel(true, Some(car(1, CENTER, Some(2))), false, true);
    assert!(empty < -1.);
    near(occupied, CENTER[2] + 2. * RADIUS);
}
