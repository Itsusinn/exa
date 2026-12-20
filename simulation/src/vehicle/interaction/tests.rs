use super::*;
use crate::{
    grid::Grid,
    vehicle::{pedestrian::VehicleObstacles, BODY_HEIGHT},
    EYE_HEIGHT,
};
use exa_protocol::{
    Equipment, EquipmentKind, FurnitureFacing, FurnitureKind, AIR, GRAVEL, PLANK, ROAD_LANDING,
    ROAD_STEP, STONE, WORLD_LIMIT,
};
use std::f32::consts::TAU;

mod intents;

const FEET: [f32; 3] = [-0.5, 4., 2.5];
const GROUND: [i32; 3] = [-1, 3, -1];
const CENTER: [f32; 3] = [-0.5, 4., -0.5];
const BAG: u64 = i64::MAX as u64 - 2;

fn road() -> Grid {
    let mut map = Grid::unknown();
    for x in [-16, 0] {
        for z in [-16, 0] {
            assert!(map.apply_chunk([x, 0, z], &[AIR; 4096]));
        }
    }
    for x in -6..=6 {
        for z in -6..=6 {
            map.set([x, 3, z], GRAVEL);
        }
    }
    map
}

fn local(map: &Grid) -> Neighborhood<'_> {
    Neighborhood {
        map,
        actors: &[],
        vehicles: &[],
    }
}

fn device(map: &mut Grid, origin: [i32; 3], kind: EquipmentKind) {
    map.equipment.insert(
        1,
        Equipment {
            id: 1,
            revision: 0,
            kind,
            origin,
            axis: u8::from(kind == EquipmentKind::Pump),
            contents: vec![],
            internal_energy_j: 0.,
            enabled: false,
            unit_enabled: false,
            utility: kind.initial_utility(),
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

fn pitch() -> f32 {
    -(EYE_HEIGHT / 3.).atan()
}

fn request(action: VehicleAction) -> VehicleRequest {
    VehicleRequest {
        player_id: 1,
        generation: 2,
        request_id: 3,
        yaw: 0.,
        pitch: pitch(),
        action,
    }
}

fn place(ground: [i32; 3]) -> VehicleRequest {
    request(VehicleAction::PlaceFrame {
        ground,
        source: 35,
        inventory_revision: BAG,
    })
}

#[test]
fn preview_and_recomputation_cross_negative_columns_and_bind_the_hit() {
    let mut map = road();
    let near = local(&map);
    let preview = near.frame_placement(FEET, 0., pitch()).unwrap();
    assert_eq!(preview.ground, GROUND);
    assert_eq!(preview.pose, VehiclePose::new(CENTER, 0.).unwrap());
    assert_eq!(
        near.resolve_vehicle(FEET, &place(GROUND), None),
        Ok(Intent::Service {
            site: Site::Place(preview),
            request: ServiceRequest::PlaceFrame { source: 35 },
            inventory_revision: BAG,
        })
    );
    assert_eq!(
        near.resolve_vehicle(FEET, &place([0, 3, -1]), None),
        Err(InteractionError::GroundMismatch)
    );
    map.unload_column([0, -1]);
    let before = map.clone();
    let req = place(GROUND);
    assert_eq!(
        local(&map).resolve_vehicle(FEET, &req, None),
        Err(Blocked::Unknown.into())
    );
    assert_eq!(map, before);
    assert_eq!(req, place(GROUND));
}

#[test]
fn canonical_headings_wrap_and_break_all_halfway_ties_towards_positive_z() {
    let map = road();
    for sign in [-1., 1.] {
        for (yaw, want) in [
            (0., 0.),
            (FRAC_PI_4.next_down(), 0.),
            (FRAC_PI_4, FRAC_PI_2),
            (FRAC_PI_2, FRAC_PI_2),
            ((3. * FRAC_PI_4).next_down(), FRAC_PI_2),
            (3. * FRAC_PI_4, PI),
            (PI, PI),
            (5. * FRAC_PI_4, PI),
            ((5. * FRAC_PI_4).next_up(), -FRAC_PI_2),
            (7. * FRAC_PI_4, -FRAC_PI_2),
            ((7. * FRAC_PI_4).next_up(), 0.),
            (TAU, 0.),
        ] {
            let yaw = sign * yaw;
            let want = if want == PI { PI } else { sign * want };
            let feet = [-0.5 - yaw.sin() * 3., 4., -0.5 + yaw.cos() * 3.];
            let placement = local(&map).frame_placement(feet, yaw, pitch()).unwrap();
            assert_eq!(placement.ground, GROUND);
            assert_eq!(placement.pose, VehiclePose::new(CENTER, want).unwrap());
        }
    }
}

#[test]
fn tops_only_and_exact_reach_including_an_ambiguous_ground_seam() {
    let mut map = road();
    let near = local(&map);
    let feet = [-0.5, 4. + BLOCK_REACH * 0.5 - EYE_HEIGHT, 3.4];
    let down = -0.5_f32.asin();
    assert_eq!(near.frame_placement(feet, 0., down).unwrap().ground, GROUND);
    assert!(near
        .frame_placement([feet[0], feet[1] + 0.001, feet[2]], 0., down)
        .is_err());
    assert!(near.frame_placement([0., 4., 2.5], 0., pitch()).is_err());
    assert!(near.frame_placement(FEET, 0., 0.).is_err());
    map.set([-1, 4, 0], STONE);
    assert_eq!(
        local(&map).frame_placement(FEET, 0., pitch()),
        Err(InteractionError::NotVisible)
    );
}

#[test]
fn invalid_view_actor_and_world_boundaries_fail_closed() {
    let map = road();
    for (feet, yaw, angle) in [
        (FEET, f32::NAN, pitch()),
        (FEET, TAU.next_up(), pitch()),
        (FEET, 0., -1.51),
        (FEET, 0., f32::INFINITY),
        ([0., f32::NAN, 0.], 0., pitch()),
        ([WORLD_LIMIT as f32, 4., 0.], 0., pitch()),
    ] {
        assert_eq!(
            local(&map).frame_placement(feet, yaw, angle),
            Err(Blocked::InvalidPose.into())
        );
    }
    let mut edge = Grid::unknown();
    assert!(edge.apply_chunk([-WORLD_LIMIT, 0, 0], &[AIR; 4096]));
    edge.set([-WORLD_LIMIT, 3, 1], STONE);
    let feet = [-WORLD_LIMIT as f32 + 0.5, 4., 4.5];
    assert_eq!(
        local(&edge).frame_placement(feet, 0., pitch()),
        Err(Blocked::OutsideWorld.into())
    );
}

#[test]
fn bridge_and_r3_contact_height_then_highest_supported_tread() {
    for step in [ROAD_STEP + 2, ROAD_LANDING] {
        let mut map = road();
        for x in -2..=0 {
            map.set([x, 4, -1], step);
            for z in -6..=-2 {
                map.set([x, 3, z], WATER);
                map.set([x, 4, z], PLANK);
            }
        }
        let near = local(&map);
        let down = -((EYE_HEIGHT - 0.5) / 3.25).atan();
        let hit = near.frame_placement(FEET, 0., down).unwrap();
        assert_eq!(hit.ground, [-1, 4, -1]);
        assert_eq!(hit.pose.position(), [-0.5, 5., -0.5]);
        near.check(hit.pose, true).unwrap();
        let bridge = near.frame_placement([-0.5, 5., -1.5], 0., pitch()).unwrap();
        assert_eq!(bridge.pose.position(), [-0.5, 5., -4.5]);
    }
}

#[test]
fn missing_support_water_furniture_and_driver_headroom() {
    let cabinet = FurnitureKind::Cabinet.block(FurnitureFacing::PosZ);
    for (cell, block) in [
        (GROUND, WATER),
        (GROUND, CHEST),
        (GROUND, cabinet),
        ([-2, 3, -1], AIR),
        ([-2, 3, -1], WATER),
        ([-2, 3, -1], cabinet),
        ([-1, 4, 1], WATER),
        ([-1, 4, 1], 255),
        ([-1, 6, -1], STONE),
    ] {
        let mut map = road();
        map.set(cell, block);
        if cell[1] == 6 {
            local(&map)
                .check(VehiclePose::new(CENTER, 0.).unwrap(), false)
                .unwrap();
        }
        assert!(
            local(&map).frame_placement(FEET, 0., pitch()).is_err(),
            "{cell:?} {block}"
        );
    }
}

#[test]
fn actor_is_excluded_from_ray_but_cannot_be_buried_alongside_others() {
    let map = road();
    let feet = [-0.5, 4., 0.5];
    assert_eq!(
        local(&map).frame_placement(feet, 0., -EYE_HEIGHT.atan()),
        Err(Blocked::Actor.into())
    );
    for (actor, error) in [
        ([-0.5, 4., 1.7], InteractionError::NotVisible),
        ([0.35, 4., -0.5], Blocked::Actor.into()),
    ] {
        let near = Neighborhood {
            actors: &[actor],
            ..local(&map)
        };
        assert_eq!(near.frame_placement(FEET, 0., pitch()), Err(error));
    }
    let neighbor = VehiclePose::new([0.85, 4., -0.5], 0.).unwrap();
    let cars = VehicleObstacles::new([(neighbor, false)]).unwrap();
    let near = Neighborhood {
        vehicles: cars.boxes(),
        ..local(&map)
    };
    assert_eq!(
        near.frame_placement(FEET, 0., pitch()),
        Err(Blocked::Vehicle.into())
    );
}

#[test]
fn occupied_seat_alone_blocks_the_ray_and_a_tied_roof_is_opaque() {
    let map = road();
    let feet = [-0.5, 6.25 - EYE_HEIGHT, 3.4];
    let down = -0.5_f32.asin();
    let other = VehiclePose::new([-0.5, 3.5, 2.25], FRAC_PI_2).unwrap();
    let roof = VehiclePose::new([-0.5, 4. - BODY_HEIGHT, -0.5], 0.).unwrap();
    for (pose, occupied, clear) in [
        (other, false, true),
        (other, true, false),
        (roof, false, false),
    ] {
        let cars = VehicleObstacles::new([(pose, occupied)]).unwrap();
        let near = Neighborhood {
            vehicles: cars.boxes(),
            ..local(&map)
        };
        let result = near.frame_placement(feet, 0., down);
        if clear {
            assert_eq!(result.unwrap().ground, GROUND);
        } else {
            assert_eq!(result, Err(InteractionError::NotVisible));
        }
    }
}

#[test]
fn precise_device_shapes_block_sight_ties_and_off_ray_clearance() {
    let mut map = road();
    let feet = [-0.5, 4., 3.5];
    let down = -(EYE_HEIGHT / 4.).atan();
    device(&mut map, [-1, 5, 2], EquipmentKind::Cable);
    assert_eq!(
        local(&map).frame_placement(feet, 0., down),
        Err(InteractionError::NotVisible)
    );
    device(&mut map, [-1, 4, -2], EquipmentKind::Cable);
    assert_eq!(
        local(&map).frame_placement(feet, 0., down),
        Err(Blocked::Equipment.into())
    );
    // Synthetic equal-distance fixture: a vertical pump ends flush with
    // the top of the selected cell. Its shape never enters the new frame.
    device(&mut map, GROUND, EquipmentKind::Pump);
    assert_eq!(
        local(&map).frame_placement(feet, 0., down),
        Err(InteractionError::NotVisible)
    );
}
