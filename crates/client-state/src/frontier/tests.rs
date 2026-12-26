//! Typed same-frame fixtures patterned after server frontier/scene tests.
//! No decoding, connection state, server projection or Client3d integration.
use super::*;
use exa_protocol::{
    community::Resident,
    frontier::{MAX_RESIDENTS, MAX_VEHICLES},
    vehicle::{Driver, VehicleTarget},
    GameMode::{Sandbox, Survival},
    WORLD_LIMIT,
};
use exa_simulation::vehicle::{drive, DRIVER_FLOOR, WIDTH};

mod movement;
mod validation;

const HERE: Feet = [10., 4., 6.];

fn player(id: u32, position: Feet) -> Actor3d {
    Actor3d {
        id,
        kind: 0,
        position,
        yaw: -1.25,
        hp: 100,
        max_hp: 100,
    }
}

fn zombie(id: u32, position: Feet) -> Actor3d {
    Actor3d {
        id,
        kind: 1,
        position,
        yaw: 0.,
        hp: 30,
        max_hp: 30,
    }
}

fn resident(faction: u8, position: Feet) -> Resident {
    let prefix = match faction {
        1 => 0x8200_0000,
        2 => 0x8300_0000,
        _ => unreachable!(),
    };
    let [x, z] = column_at(position).map(|v| (v + WORLD_LIMIT / CHUNK_EDGE) as u32);
    Resident {
        id: prefix | x << 12 | z,
        faction,
        position,
        yaw: 0.,
        greeting: faction == 2,
    }
}

fn car(id: u64, anchor: Feet, driver: Option<u32>) -> VehicleSnapshot {
    VehicleSnapshot {
        target: VehicleTarget { id, revision: 7 },
        anchor,
        yaw: 0.,
        speed_mm_s: 0,
        durability: [Some(100); 5],
        fuel_millijoules: 0,
        driver: driver.map(|player_id| Driver {
            player_id,
            yaw: -1.25,
            pitch: 0.75,
        }),
    }
}

fn seated(v: VehicleSnapshot) -> Actor3d {
    let d = v.driver.unwrap();
    let feet = VehiclePose::new(v.anchor, v.yaw).unwrap().driver_feet();
    Actor3d {
        yaw: d.yaw,
        ..player(d.player_id, feet)
    }
}

fn rows(cars: Vec<VehicleSnapshot>, residents: Vec<Resident>) -> PublicScene {
    PublicScene::new(cars, residents).unwrap()
}

#[test]
fn two_factions_and_legacy_zombies_share_prefixes_only() {
    let position = [-280., 38., -104.];
    let clinic = resident(1, [-312., 38., -152.]);
    let west = resident(2, [-312., 38., -56.]);
    let east = resident(2, [-248., 38., -72.]);
    assert_eq!(
        [clinic.id, west.id, east.id],
        [0x827e_c7f6, 0x837e_c7fc, 0x837f_07fb]
    );
    let scene = rows(vec![], vec![clinic, west, east]);
    let mut actors = [
        player(1, position),
        player(2, [-312., 38., -151.]),
        zombie(clinic.id + 1, [-281., 38., -104.]),
        zombie(west.id + 1, [-282., 38., -104.]),
    ];
    let prepared = PreparedScene::new(Survival, 1, position, &actors, scene.clone()).unwrap();
    assert_eq!(prepared.rows(), &scene);
    assert_eq!(
        prepared.obstacles().residents,
        &[clinic.position, west.position, east.position]
    );
    assert_eq!(prepared.split_walkers().0, &[actors[1].position]);
    assert_eq!(
        prepared.split_walkers().1,
        &[actors[2].position, actors[3].position]
    );
    assert_eq!(prepared.walkers().len(), 3);
    actors[2].id = clinic.id;
    assert_eq!(
        PreparedScene::new(Survival, 1, position, &actors, scene).unwrap_err(),
        Error::Public(frontier::Error::ResidentAsActor)
    );
}

#[test]
fn both_drivers_keep_their_boxes_without_becoming_walkers() {
    let mut local = car(7, [5., 4., 6.], Some(2));
    local.yaw = 0.45;
    local.speed_mm_s = drive::BOOST_MM_S;
    let mut remote = car(3, [240., 4., 6.], Some(1));
    remote.durability[0] = Some(0);
    let parked = car(11, [16., 4., 10.], None);
    let actors = [
        seated(remote),
        seated(local),
        player(3, HERE),
        zombie(FIRST_NPC, [8., 4., 6.]),
    ];
    let scene = rows(vec![remote, local, parked], vec![]);
    let original = scene.vehicles().as_ptr();
    let prepared = PreparedScene::new(Survival, 2, actors[1].position, &actors, scene).unwrap();
    assert_eq!(prepared.rows().vehicles().as_ptr(), original);
    assert_eq!(prepared.walkers(), &[HERE, actors[3].position]);
    assert_eq!(prepared.obstacles().vehicles.boxes().len(), 5);
    for v in [local, remote] {
        let driver = v.driver.unwrap();
        let (row, state) = prepared.driven_by(driver.player_id).unwrap();
        assert_eq!(prepared.vehicle(v.target.id), Some((row, state)));
        assert_eq!(*row, v);
        assert_eq!(state.speed_mm_s(), v.speed_mm_s);
        assert_eq!(state.pose.yaw(), v.yaw);
        assert_ne!(state.pose.yaw(), driver.yaw);
        assert!(row.validated_assembly().is_some());
        let others: Vec<_> = prepared.other_boxes(v.target.id).collect();
        assert_eq!(others.len(), 3);
        for b in state.pose.occupancy(true) {
            assert!(prepared.obstacles().vehicles.boxes().contains(&b));
            assert!(!others.contains(&b));
        }
    }
    assert!(prepared.driven_by(3).is_none());
    assert!(prepared.vehicle(9).is_none());
    // A closed but still registered peer has exactly the same public facts.
    let mut distant = remote;
    distant.driver = None;
    assert_eq!(
        PreparedScene::new(
            Survival,
            2,
            actors[1].position,
            &actors,
            rows(vec![distant, local], vec![])
        )
        .unwrap_err(),
        Error::DistantVehicle(3)
    );
}

#[test]
fn sandbox_corner_needs_positive_volume_and_no_occupied_seat_or_patrol() {
    let p = [-0.5, 4., 48.5];
    let actors = [player(1, p), player(2, [-74., 4., -8.])];
    let prepare = |v, r| PreparedScene::new(Sandbox, 1, p, &actors, rows(vec![v], r));
    let cross = car(1, [-64.25, 4., -0.25], None);
    assert_eq!(
        prepare(cross, vec![])
            .unwrap()
            .obstacles()
            .vehicles
            .boxes()
            .len(),
        1
    );
    // Use a negative seam where the rounded f32 face is exactly on it.
    let viewer = [0.5, 4., 48.5];
    let at_seam = |v| {
        PreparedScene::new(
            Sandbox,
            1,
            viewer,
            &[player(1, viewer)],
            rows(vec![v], vec![]),
        )
    };
    let touch = car(2, [-48. - WIDTH / 2., 4., 2.], None);
    assert_eq!(
        VehiclePose::new(touch.anchor, 0.).unwrap().bounds().max[0],
        -48.
    );
    assert_eq!(at_seam(touch).unwrap_err(), Error::DistantVehicle(2));
    let mut rotated = touch;
    rotated.yaw = std::f32::consts::FRAC_PI_2;
    assert!(at_seam(rotated).is_ok());
    assert_eq!(
        prepare(cross, vec![resident(1, [-2., 4., 49.])]).unwrap_err(),
        Error::Sandbox
    );
    let occupied = car(3, [5., 4., 6.], Some(2));
    let frame = [player(1, p), seated(occupied)];
    assert_eq!(
        PreparedScene::new(Sandbox, 1, p, &frame, rows(vec![occupied], vec![])).unwrap_err(),
        Error::Sandbox
    );
}

#[test]
fn missing_survival_viewer_falling_and_world_edges() {
    let limit = WORLD_LIMIT as f32;
    for (x, center) in [(-limit, -limit + 2.), (limit - 0.5, limit - 2.)] {
        let p = [x, -0.5, 4.];
        let scene = rows(vec![car(1, [center, 4., 5.], None)], vec![]);
        for actors in [vec![], vec![player(1, p)]] {
            let prepared = PreparedScene::new(Survival, 1, p, &actors, scene.clone()).unwrap();
            assert!(prepared.walkers().is_empty());
            assert!(prepared.vehicle(1).is_some());
        }
    }
    for p in [
        [limit, 4., 0.],
        [-limit - 1., 4., 0.],
        [0., f32::INFINITY, 0.],
    ] {
        assert_eq!(
            PreparedScene::new(Survival, 1, p, &[], PublicScene::default()).unwrap_err(),
            Error::Public(frontier::Error::InvalidReceiver)
        );
    }
    let mut fatal = player(2, HERE);
    fatal.hp = 0;
    let frame = [player(1, [2., 4., 5.]), fatal];
    let prepared = PreparedScene::new(
        Sandbox,
        1,
        frame[0].position,
        &frame,
        PublicScene::default(),
    )
    .unwrap();
    assert!(prepared.walkers().is_empty());
}
