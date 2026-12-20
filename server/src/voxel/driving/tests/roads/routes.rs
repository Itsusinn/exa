use super::*;
use std::f32::consts::FRAC_PI_2;

fn axes(forward: f32, strafe: f32) -> PlayerInput {
    PlayerInput {
        forward,
        strafe,
        ..Default::default()
    }
}

fn cells(leg: &[[f32; 3]]) -> Vec<[i32; 2]> {
    let mut cells: Vec<_> = leg
        .iter()
        .map(|&[x, _, z]| [x.floor() as i32, z.floor() as i32])
        .collect();
    cells.dedup();
    cells
}

// The last drive_once has checked the received World3d against the queued
// input. The idle tick at the far end must still be visible on the way back.
fn check_return_ack(trip: &Journey) {
    let seq = trip.drained_seq();
    assert_eq!(trip.vehicle().driver, Some(1));
    assert!(trip.vehicle().state.speed_mm_s() < 0);
    assert_ne!(u64::from(seq), trip.w.tick);
    println!("return tick={} seq={seq}", trip.w.tick);
}

#[test]
fn timber_bridge_with_assist_return_and_reload() {
    let west = [26.8, 27., 25.5];
    let east = [41.43, 28., 25.5];
    let mut trip = Journey::start(200, west, FRAC_PI_2, &[[1, 1], [2, 1]]);
    let map = &trip.w.terrain;
    assert_eq!(map.get([32, 24, 25]), WATER);
    for x in 28..=39 {
        assert_eq!(map.get([x, 26, 25]), PLANK);
    }

    let brake = PlayerInput {
        jump: true,
        ..Default::default()
    };
    trip.hold(40, axes(1., 0.));
    assert_eq!(trip.vehicle().state.speed_mm_s(), drive::PEDAL_MM_S);
    trip.check_load(0);
    trip.hold(
        24,
        PlayerInput {
            sprint: true,
            ..axes(1., 0.)
        },
    );
    assert_eq!(trip.vehicle().state.speed_mm_s(), 9600);
    trip.check_load(1_890_000);
    trip.hold(28, brake);
    trip.leave(east, 1_890_000);
    trip.enter();
    trip.hold(152, axes(-1., 0.));
    assert_eq!(trip.vehicle().state.speed_mm_s(), -drive::REVERSE_MM_S);
    check_return_ack(&trip);
    trip.hold(9, brake);
    trip.leave(west, 1_890_000);

    assert_eq!(trip.positions.len(), 253);
    let mut expected: Vec<_> = (26..=41).map(|x| [x, 25]).collect();
    for leg in [&trip.positions[..92], &trip.positions[92..]] {
        assert_eq!(cells(leg), expected);
        for &[x, y, z] in leg {
            if (28.0..40.).contains(&x) {
                assert_eq!(y, 27.);
                assert!((z - 25.5).abs() < 0.01);
            }
        }
        expected.reverse();
    }
    for (tick, y) in [(78_usize, 27.5), (82, 28.), (107, 27.5), (112, 27.)] {
        assert_eq!(trip.positions[tick - 1][1], y);
        assert_ne!(trip.positions[tick - 2][1], y);
    }
    trip.reopen();
}

// B2d measured these 1.5 m/s arcs. Keep steering during the 20 coast
// ticks. The same sequence inverts the longitudinal axis on the way home.
fn roll(trip: &mut Journey, ticks: usize, reverse: bool, steer: f32) {
    let forward = if reverse { -0.5 } else { 1. / 7. };
    trip.hold(ticks, axes(forward, steer));
    assert_eq!(
        trip.vehicle().state.speed_mm_s(),
        if reverse { -1500 } else { 1500 }
    );
    // Only return straights, not the short reverse arc of an outbound bend.
    if reverse && steer == 0. {
        check_return_ack(trip);
    }
    trip.hold(20, axes(0., steer));
    assert_eq!(trip.vehicle().state.speed_mm_s(), 0);
}

fn bend(trip: &mut Journey, reverse: bool, sign: f32) {
    let steer = if reverse { -sign } else { sign };
    for (ticks, back, scale) in [
        (22, reverse, 0.9903057),
        (11, !reverse, -0.9774083),
        (22, reverse, 0.9903057),
    ] {
        roll(trip, ticks, back, steer * scale);
    }
    let yaw = if sign < 0. { -FRAC_PI_2 } else { 0. };
    assert!((trip.vehicle().state.pose.yaw() - yaw).abs() < 0.001);
}

#[test]
fn both_town_gates_with_two_bends_each_way_on_pedals() {
    // B2d's measured centreline, including both pivots exactly once.
    let mut path: Vec<_> = (-205..=-164)
        .rev()
        .map(|z| [-300, z])
        .chain((-305..=-301).rev().map(|x| [x, -205]))
        .chain((-222..=-206).rev().map(|z| [-305, z]))
        .collect();
    assert_eq!(path.len(), 64);
    let south = [-299.5, 26., -163.5];
    let north = [-304.5, 30., -221.5];
    let columns = [[-19, -11], [-19, -12], [-19, -13], [-20, -13], [-20, -14]];
    let mut road = columns.to_vec();
    road.push([-19, -14]); // shoulder at the north gate
    let mut trip = Journey::start(12345, south, 0., &road);
    let map = &trip.w.terrain;
    let initial_columns = map.columns().len();
    for &[x, z] in &path {
        assert!(
            (25..=29).any(|y| matches!(map.get([x, y, z]), GRAVEL | PLANK)),
            "road at {x},{z}"
        );
    }
    for tread in [
        [-300, 26, -168],
        [-300, 27, -176],
        [-300, 27, -188],
        [-301, 27, -205],
        [-305, 28, -206],
        [-305, 29, -215],
    ] {
        assert!(road_step(map.get(tread)), "{tread:?}");
    }

    let mut expected = columns;
    for (reverse, first, last, end) in [(false, 793, 313, north), (true, 313, 793, south)] {
        let start = trip.positions.len();
        roll(&mut trip, first, reverse, 0.);
        bend(&mut trip, reverse, -1.);
        roll(&mut trip, 51, reverse, 0.);
        bend(&mut trip, reverse, 1.);
        roll(&mut trip, last, reverse, 0.);
        trip.leave(end, 0);

        let leg = &trip.positions[start..];
        assert_eq!(leg.len(), 1447);
        assert_eq!(cells(leg), path);
        let mut actual: Vec<_> = leg.iter().copied().map(column_at).collect();
        actual.dedup();
        assert_eq!(actual, expected);
        if !reverse {
            path.reverse();
            expected.reverse();
            trip.enter();
        }
    }
    for dy in [0.5, -0.5] {
        assert_eq!(
            trip.positions
                .windows(2)
                .filter(|p| p[1][1] - p[0][1] == dy)
                .count(),
            16
        );
    }
    assert!(trip.w.terrain.columns().len() > initial_columns);
}
