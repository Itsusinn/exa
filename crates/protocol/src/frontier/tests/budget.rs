//! Structural size sample only. Synthetic layers and dense zombies do not
//! establish support, spawn feasibility, line of sight or a full wire budget.

use super::*;
use crate::{messages::V36Message, Body, CharacterLife, Snapshot3d, SurvivalSnapshot};
use exa_codec::frame::MAX_BODY;

const PLAYERS: usize = 16;
const NPCS: usize = 10_000;
mod combined;

fn sample() -> (PublicScene, Snapshot3d) {
    let mut residents = Vec::new();
    for faction in Faction::ALL {
        for x in -VIEW_RADIUS..=VIEW_RADIUS {
            for z in -VIEW_RADIUS..=VIEW_RADIUS {
                residents.push(resident(faction, x, z));
            }
        }
    }
    let mut actors = Vec::with_capacity(PLAYERS + NPCS - residents.len());
    let mut vehicles = Vec::with_capacity(MAX_VEHICLES);
    for i in 0..MAX_VEHICLES {
        // Four 32 x 32 layers. Put the first driver in the centre column.
        let cell = (i + 16 * 32 + 16) % 1024;
        let x = (cell % 32) as f32 * 3. - 46.5;
        let z = (cell / 32) as f32 * 3. - 46.5;
        let y = 32. + (i / 1024) as f32 * 4.;
        let driver = (i < PLAYERS).then(|| i32::MAX as u32 - (PLAYERS - 1 - i) as u32);
        let mut car = vehicle(i64::MAX as u64 - MAX_VEHICLES as u64 + i as u64, driver);
        car.anchor = [x, y, z];
        if let Some(id) = driver {
            car.speed_mm_s = 10_500;
            actors.push(Actor3d {
                position: [x, y + 0.3, z],
                ..player(id)
            });
        }
        vehicles.push(car);
    }
    let position = actors[0].position;
    for i in 0..NPCS - residents.len() {
        actors.push(Actor3d {
            id: 0x8100_0000 + i as u32,
            kind: 1,
            position: [
                (i % 50) as f32 - 24.,
                24. + (i / 2500) as f32 * 2.,
                ((i / 50) % 50) as f32 - 24.,
            ],
            yaw: PI,
            hp: 30,
            max_hp: 30,
        });
    }
    let scene = PublicScene::new(vehicles, residents).unwrap();
    let snapshot = Snapshot3d {
        survival: Some(Box::new(SurvivalSnapshot {
            life: CharacterLife {
                generation: u32::MAX,
                died_at: None,
            },
            craft: None,
            utility: None,
            death_cause: None,
            needs: Default::default(),
            remains: vec![],
        })),
        seq: u32::MAX,
        body: Body {
            position,
            velocity: [0.; 3],
            grounded: true,
        },
        flying: false,
        actors,
        items: vec![],
        hp: 100,
        inventory: Default::default(),
        log: vec![],
        container: None,
        container_error: String::new(),
    };
    (scene, snapshot)
}

#[test]
fn compact_scene_and_temporary_world_pair_fit_body_sample() {
    let (scene, snapshot) = sample();
    assert_eq!(MAX_BODY, 1_048_576);
    assert_eq!(scene.vehicles().len(), 4096);
    assert_eq!(scene.residents().len(), 98);
    assert_eq!(
        scene
            .vehicles()
            .iter()
            .filter(|v| v.driver.is_some())
            .count(),
        PLAYERS
    );
    assert_eq!(snapshot.actors.len(), 9902 + PLAYERS);
    scene
        .validate_for(snapshot.body.position, &snapshot.actors)
        .unwrap();

    let public = roundtrip(&scene).len();
    let outer = rmp_serde::to_vec(&snapshot).unwrap().len();
    let pair = rmp_serde::to_vec(&(&snapshot, &scene)).unwrap();
    let (decoded, received): (Snapshot3d, PublicScene) = rmp_serde::from_slice(&pair).unwrap();
    assert_eq!(decoded, snapshot);
    assert_eq!(received, scene);
    received
        .validate_for(decoded.body.position, &decoded.actors)
        .unwrap();
    assert_eq!(pair.len(), 1 + outer + public);

    let message = V36Message::World3d(snapshot);
    let wrapped = rmp_serde::to_vec(&(&message, &scene)).unwrap().len();
    for (label, bytes) in [
        ("PublicScene", public),
        ("Snapshot3d", outer),
        ("(Snapshot3d, PublicScene)", pair.len()),
        ("(ServerMessage::World3d, PublicScene)", wrapped),
    ] {
        assert!(bytes <= MAX_BODY, "{label} exceeds body limit: {bytes}");
        println!("4096 vehicles, 16 drivers, 98 residents, 9902 zombies, 16 players | {label}: {bytes} bytes, {} remaining of {MAX_BODY}", MAX_BODY - bytes);
    }
}
