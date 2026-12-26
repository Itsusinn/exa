use super::*;
use exa_protocol::{
    column_at,
    community::Resident,
    frontier::PublicScene,
    vehicle::{Driver, VehicleSnapshot},
    Actor3d, Equipment, EquipmentKind, GameMode, AIR, CHUNK_EDGE, PLANK, STONE, WORLD_LIMIT,
};
use exa_simulation::{equipment::ray_box, vehicle::VehiclePose, EYE_HEIGHT};
use std::f32::consts::{FRAC_PI_2, PI, TAU};

mod placement;
mod residents;
mod vehicles;

const FEET: Feet = [-0.5, 4., 2.5];
const CENTER: Feet = [-0.5, 4., -0.5];
const DRIVER: Driver = Driver {
    player_id: 2,
    yaw: 0.,
    pitch: 0.,
};
const ZOMBIE: u32 = 1 << 31;

fn road() -> Grid {
    let mut map = Grid::unknown();
    for x in [-16, 0] {
        for z in [-16, 0] {
            assert!(map.apply_chunk([x, 0, z], &[AIR; 4096]));
        }
    }
    for x in -6..=6 {
        for z in -6..=6 {
            map.set([x, 3, z], PLANK);
        }
    }
    map
}

fn pipe(map: &mut Grid, origin: [i32; 3]) {
    map.equipment.insert(
        1,
        Equipment {
            id: 1,
            revision: 0,
            kind: EquipmentKind::Pipe,
            origin,
            axis: 1,
            contents: vec![],
            internal_energy_j: 0.,
            enabled: false,
            unit_enabled: false,
            utility: None,
            opening: 1.,
            pump_reversed: false,
            pipe_ends: None,
            tank_size: None,
            column_design: None,
            thermal: None,
            reading: None,
        },
    );
}

fn actor(id: u32, position: Feet) -> Actor3d {
    let npc = id >= ZOMBIE;
    let hp = if npc { 30 } else { 100 };
    Actor3d {
        id,
        kind: u8::from(npc),
        position,
        yaw: 0.,
        hp,
        max_hp: hp,
    }
}

fn person(faction: u8, position: Feet) -> Resident {
    let [x, z] = column_at(position).map(|c| (c + WORLD_LIMIT / CHUNK_EDGE) as u32);
    let prefix = if faction == 1 {
        0x8200_0000
    } else {
        0x8300_0000
    };
    Resident {
        id: prefix | x << 12 | z,
        position,
        faction,
        yaw: 0.,
        greeting: faction == 2,
    }
}

fn car(id: u64, anchor: Feet) -> VehicleSnapshot {
    VehicleSnapshot {
        target: VehicleTarget { id, revision: 37 },
        anchor,
        yaw: 0.,
        speed_mm_s: 0,
        durability: [Some(100); 5],
        fuel_millijoules: 0,
        driver: None,
    }
}

fn scene(
    mut cars: Vec<VehicleSnapshot>,
    mut people: Vec<Resident>,
    mut actors: Vec<Actor3d>,
) -> PreparedScene {
    cars.sort_by_key(|c| c.target.id);
    people.sort_by_key(|r| r.id);
    for c in &cars {
        if let Some(d) = c.driver {
            let feet = VehiclePose::new(c.anchor, c.yaw).unwrap().driver_feet();
            actors.push(Actor3d {
                yaw: d.yaw,
                ..actor(d.player_id, feet)
            });
        }
    }
    if !actors.iter().any(|a| a.id == 1) {
        actors.push(actor(1, FEET));
    }
    actors.sort_by_key(|a| a.id);
    PreparedScene::new(
        GameMode::Survival,
        1,
        actors[0].position,
        &actors,
        PublicScene::new(cars, people).unwrap(),
    )
    .unwrap()
}

fn aim(s: &PreparedScene, map: &Grid, pitch: f32) -> Option<Target> {
    s.preview(map, FEET, 0., pitch)?.target(4, 9)
}

#[test]
fn invalid_view_and_local_driver_have_no_walking_context() {
    let map = road();
    let s = scene(vec![], vec![person(1, CENTER)], vec![]);
    for (feet, yaw, pitch) in [
        (FEET, TAU.next_up(), 0.),
        (FEET, 0., -1.51),
        (FEET, f32::NAN, 0.),
        (FEET, 0., f32::INFINITY),
        ([f32::NAN, 4., 1.], 0., 0.),
        ([WORLD_LIMIT as f32, 4., 1.], 0., 0.),
    ] {
        assert!(s.preview(&map, feet, yaw, pitch).is_none());
    }
    assert!(s.preview(&Grid::unknown(), FEET, 0., 0.).is_none());
    let mut own = car(7, FEET);
    own.driver = Some(Driver {
        player_id: 1,
        ..DRIVER
    });
    let seated = scene(vec![own], vec![person(1, CENTER)], vec![]);
    assert!(seated.preview(&map, FEET, 0., 0.).is_none());
}

#[test]
fn near_resident_beats_vehicle_and_an_invalid_near_body_still_blocks() {
    let mut map = road();
    let rear = car(5, [-0.5, 4., -1.5]);
    let front = person(1, [-0.5, 4., 1.5]);
    let both = scene(vec![rear], vec![front], vec![]);
    assert_eq!(aim(&both, &map, -0.25), Some(Target::Resident(front.id)));
    map.set([-1, 3, 1], AIR);
    assert_eq!(aim(&both, &map, -0.25), None);
    let alone = scene(vec![rear], vec![], vec![]);
    assert_eq!(aim(&alone, &map, -0.25), Some(Target::Vehicle(rear.target)));
}

#[test]
fn player_and_zombie_occlude_both_kinds_of_target() {
    let map = road();
    let p = person(1, CENTER);
    let v = car(1, CENTER);
    for id in [3, ZOMBIE] {
        for (x, clear) in [(-0.5, false), (1.5, true)] {
            let body = actor(id, [x, 4., 1.5]);
            let resident = scene(vec![], vec![p], vec![body.clone()]);
            let vehicle = scene(vec![v], vec![], vec![body]);
            assert_eq!(aim(&resident, &map, 0.).is_some(), clear);
            assert_eq!(aim(&vehicle, &map, -0.25).is_some(), clear);
        }
    }
}
