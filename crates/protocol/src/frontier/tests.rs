use super::*;
use crate::{
    vehicle::{Driver, VehicleTarget},
    CHUNK_EDGE, VIEW_RADIUS, WORLD_LIMIT,
};
use exa_model::{
    community::Faction::{self, RoadCrew, ValleyAid},
    vehicle::{FUEL_CAPACITY_MILLIJOULES, MAX_DURABILITY},
};
use std::f32::consts::{FRAC_PI_4, PI};

mod budget;
mod encoding;

const FEET: [f32; 3] = [-0.25, 24., -0.25];

fn vehicle(id: u64, driver: Option<u32>) -> VehicleSnapshot {
    VehicleSnapshot {
        target: VehicleTarget {
            id,
            revision: i64::MAX as u64 - 2,
        },
        anchor: [48.25, 24., -16.],
        yaw: FRAC_PI_4,
        speed_mm_s: 0,
        durability: [Some(MAX_DURABILITY); 5],
        fuel_millijoules: FUEL_CAPACITY_MILLIJOULES,
        driver: driver.map(|player_id| Driver {
            player_id,
            yaw: -PI,
            pitch: 1.5,
        }),
    }
}

fn resident(faction: Faction, x: i32, z: i32) -> Resident {
    // B3a canonical home key. Keep this fixture independent of the server.
    let [cx, cz] = [x, z].map(|v| (v + WORLD_LIMIT / CHUNK_EDGE) as u32);
    let prefix = match faction {
        ValleyAid => 0x8200_0000,
        RoadCrew => 0x8300_0000,
    };
    Resident {
        id: prefix | (cx << 12) | cz,
        faction: faction as u8,
        position: [
            (x * CHUNK_EDGE + faction as i32 * 2) as f32,
            24.,
            (z * CHUNK_EDGE + 2) as f32,
        ],
        yaw: PI,
        greeting: faction == RoadCrew,
    }
}

fn player(id: u32) -> Actor3d {
    Actor3d {
        id,
        kind: 0,
        position: [48.25, 24.3, -16.],
        yaw: -PI,
        hp: 100,
        max_hp: 100,
    }
}

fn roundtrip(scene: &PublicScene) -> Vec<u8> {
    let bytes = rmp_serde::to_vec(scene).unwrap();
    assert_eq!(
        &rmp_serde::from_slice::<PublicScene>(&bytes).unwrap(),
        scene
    );
    bytes
}

fn rejected(vehicles: Vec<VehicleSnapshot>, residents: Vec<Resident>, error: Error) {
    let raw = rmp_serde::to_vec(&(&vehicles, &residents)).unwrap();
    assert!(rmp_serde::from_slice::<PublicScene>(&raw).is_err());
    let invalid = PublicScene {
        vehicles,
        residents,
    };
    assert_eq!(invalid.validate(), Err(error));
    assert!(rmp_serde::to_vec(&invalid).is_err());
    assert_eq!(
        PublicScene::new(invalid.vehicles, invalid.residents),
        Err(error)
    );
}

#[test]
fn empty_scene_and_life_transitions_need_no_local_actor() {
    let empty = PublicScene::new(vec![], vec![]).unwrap();
    assert_eq!(empty, PublicScene::default());
    assert_eq!(roundtrip(&empty), [0x92, 0x90, 0x90]);
    assert_eq!(empty.validate_for(FEET, &[]), Ok(()));
    assert_eq!(
        empty.validate_for(FEET, &[player(1), Actor3d { hp: 0, ..player(2) }]),
        Ok(())
    );
    assert_eq!(empty.validate_for([0., -0.5, 0.], &[]), Ok(()));
    for bad in [
        [f32::NAN; 3],
        [WORLD_LIMIT as f32, 0., 0.],
        [0., f32::INFINITY, 0.],
    ] {
        assert_eq!(empty.validate_for(bad, &[]), Err(Error::InvalidReceiver));
    }
}

#[test]
fn both_factions_and_whole_diagonal_vehicle_have_only_public_rows() {
    let car = vehicle((1 << 53) + 1, Some(7));
    // Near X ends at 48. This rotated car straddles that seam and Z = -16.
    assert_eq!(column_at(car.anchor), [3, -1]);
    assert_ne!(car.yaw, car.driver.unwrap().yaw);
    let aid = resident(ValleyAid, -1, -1);
    let crew = resident(RoadCrew, -1, -1);
    let scene = PublicScene::new(vec![car], vec![aid, crew]).unwrap();
    assert_eq!(scene.validate_for(FEET, &[player(7)]), Ok(()));
    assert_eq!(scene.vehicles(), &[car]);
    assert_eq!(scene.residents(), &[aid, crew]);
    assert_eq!(scene.vehicle(car.target.id), Some(&car));
    assert_eq!(scene.vehicle(car.target.id - 1), None);
    assert_eq!(scene.resident(crew.id), Some(&crew));
    assert_eq!(scene.resident(aid.id + 1), None);
    assert_eq!(
        roundtrip(&scene),
        rmp_serde::to_vec(&([car], [aid, crew])).unwrap()
    );
}

#[test]
fn homes_use_floor_and_inclusive_square_clipped_to_the_world() {
    assert_eq!(column_at(FEET), [-1, -1]);
    for (x, z) in [(-4, -4), (2, 2), (-4, 2), (2, -4)] {
        let scene = PublicScene::new(vec![], vec![resident(ValleyAid, x, z)]).unwrap();
        assert_eq!(scene.validate_for(FEET, &[]), Ok(()));
    }
    for (x, z) in [(-5, -1), (-1, -5), (3, -1), (-1, 3)] {
        let scene = PublicScene::new(vec![], vec![resident(RoadCrew, x, z)]).unwrap();
        assert_eq!(scene.validate_for(FEET, &[]), Err(Error::DistantResident));
    }
    let corner = resident(ValleyAid, -2048, -2048);
    assert_eq!(corner.id, 0x8200_0000);
    let scene = PublicScene::new(vec![], vec![corner]).unwrap();
    assert_eq!(scene.validate_for([-32768., 1., -32768.], &[]), Ok(()));
    assert_eq!(
        scene.validate_for([32767., 1., 32767.], &[]),
        Err(Error::DistantResident)
    );
}

#[test]
fn remote_driver_changes_and_unboards_without_stale_membership() {
    let mut car = vehicle(1, Some(9));
    car.target.revision = 10;
    car.anchor = [1600., 24., -1600.];
    for id in [Some(9), Some(10), None] {
        let actors = [9, 10].map(|actor_id| Actor3d {
            position: if Some(actor_id) == id {
                [1600., 24.3, -1600.]
            } else {
                [actor_id as f32 * 2., 24., 0.]
            },
            ..player(actor_id)
        });
        car.driver = vehicle(1, id).driver;
        car.target.revision += 1;
        let scene = PublicScene::new(id.map(|_| car).into_iter().collect(), vec![]).unwrap();
        assert_eq!(scene.validate_for(FEET, &actors), Ok(()));
        assert_eq!(
            scene.validate_for(FEET, &[]),
            if id.is_none() {
                Ok(())
            } else {
                Err(Error::MissingDriverActor)
            }
        );
        if let Some(driver) = id {
            assert_eq!(
                scene.validate_for(FEET, &[player(19 - driver)]),
                Err(Error::MissingDriverActor)
            );
        }
        roundtrip(&scene);
    }
}

#[test]
fn each_seat_needs_exactly_one_live_player_even_among_mixed_rows() {
    let scene = PublicScene::new(vec![vehicle(1, Some(4)), vehicle(2, Some(7))], vec![]).unwrap();
    let zombie = Actor3d {
        kind: 1,
        ..player(0x8100_0000)
    };
    assert_eq!(
        scene.validate_for(FEET, &[player(7), zombie.clone(), player(4), player(8)]),
        Ok(())
    );
    assert_eq!(
        scene.validate_for(FEET, &[zombie, player(4)]),
        Err(Error::MissingDriverActor)
    );
    assert_eq!(
        scene.validate_for(FEET, &[player(7), player(4), player(7)]),
        Err(Error::DuplicateDriverActor)
    );
    for wrong in [
        Actor3d {
            kind: 1,
            ..player(7)
        },
        Actor3d { hp: 0, ..player(7) },
        Actor3d {
            hp: -1,
            ..player(7)
        },
    ] {
        assert_eq!(
            scene.validate_for(FEET, &[player(4), wrong.clone()]),
            Err(Error::InvalidDriverActor)
        );
        assert_eq!(
            scene.validate_for(FEET, &[player(7), player(4), wrong]),
            Err(Error::InvalidDriverActor)
        );
    }
}

// EntityData v2 preserves any high-half network ID on restore.
fn legacy_zombie(id: u32) -> Actor3d {
    Actor3d {
        id,
        kind: 1,
        position: [-8., 24., -8.],
        yaw: 0.,
        hp: 30,
        max_hp: 30,
    }
}

#[test]
fn legacy_zombie_without_matching_resident_is_accepted() {
    let scene = PublicScene::default();
    for id in [0x8200_0000, 0x82ff_ffff, 0x8300_0000, 0x83ff_ffff] {
        assert_eq!(
            scene.validate_for(FEET, &[legacy_zombie(id)]),
            Ok(()),
            "{id:#x}"
        );
    }
}

#[test]
fn only_exact_same_frame_resident_ids_conflict_with_legacy_zombies() {
    for faction in Faction::ALL {
        let row = resident(faction, -1, -1);
        let other = resident(faction, -1, 0);
        let actors = [legacy_zombie(row.id)];
        let miss = PublicScene::new(vec![], vec![other]).unwrap();
        let hit = PublicScene::new(vec![], vec![row, other]).unwrap();
        assert_eq!(miss.validate_for(FEET, &actors), Ok(()));
        assert_eq!(hit.validate_for(FEET, &actors), Err(Error::ResidentAsActor));
        assert_eq!(miss.validate_for(FEET, &actors), Ok(()));
        // Same home bits with the other faction's prefix are a miss.
        assert_eq!(
            hit.validate_for(FEET, &[legacy_zombie(row.id ^ 0x0100_0000)]),
            Ok(())
        );
    }
}

#[test]
fn both_factions_reject_collisions_at_first_and_last_home_keys() {
    for column in [-2048, 2047] {
        let rows = Faction::ALL.map(|f| resident(f, column, column));
        let scene = PublicScene::new(vec![], rows.to_vec()).unwrap();
        for row in rows {
            let mut zombie = legacy_zombie(row.id);
            zombie.position = row.position;
            assert_eq!(
                scene.validate_for(row.position, &[zombie]),
                Err(Error::ResidentAsActor)
            );
        }
    }
}

#[test]
fn missing_resident_does_not_authorize_a_player_or_an_unknown_kind() {
    let rows = Faction::ALL.map(|f| resident(f, -1, -1));
    let populated = PublicScene::new(vec![], rows.to_vec()).unwrap();
    for scene in [PublicScene::default(), populated] {
        for row in rows {
            for kind in [0, 2, u8::MAX] {
                assert_eq!(
                    scene.validate_for(
                        FEET,
                        &[Actor3d {
                            kind,
                            ..player(row.id)
                        }]
                    ),
                    Err(Error::ResidentAsActor)
                );
            }
        }
    }
}

#[test]
fn legacy_zombies_never_supply_or_hide_a_driver() {
    let scene = PublicScene::new(vec![vehicle(1, Some(7))], vec![]).unwrap();
    for id in [0x8200_0007, 0x8300_0007] {
        let zombie = legacy_zombie(id);
        assert_eq!(
            scene.validate_for(FEET, std::slice::from_ref(&zombie)),
            Err(Error::MissingDriverActor)
        );
        assert_eq!(
            scene.validate_for(FEET, &[zombie.clone(), player(7)]),
            Ok(())
        );
        assert_eq!(
            scene.validate_for(FEET, &[player(7), zombie, player(7)]),
            Err(Error::DuplicateDriverActor)
        );
    }
}
