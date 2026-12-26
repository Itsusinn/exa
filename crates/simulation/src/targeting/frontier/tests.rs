use super::Obstacles;
use crate::{
    clear_line_grid, container_reachable,
    equipment::{self, CollisionBox},
    grid::Grid,
    pipe_route::{resolve_anchor, resolve_anchor_with_obstacles},
    targeted_container,
    targeting::{target_block, BlockHit},
    vehicle::{pedestrian::VehicleObstacles, VehiclePose},
    EYE_HEIGHT,
};
use exa_model::{
    block::{AIR, BIRCH_LEAVES, CHEST, GRASS, LEAVES, PINE_LEAVES, ROAD_LANDING, STONE, WATER},
    furniture::{FurnitureFacing::PosZ, FurnitureKind::Shelf},
    Equipment, EquipmentKind, PipeAnchor,
};
use std::f32::consts::{FRAC_PI_2, FRAC_PI_4};

const FEET: [f32; 3] = [10.5, 1., 10.5];
const CELL: [i32; 3] = [10, 2, 7];
const BETWEEN: [f32; 3] = [10.5, 1., 9.5];

fn pipe(map: &mut Grid) {
    map.equipment
        .insert(1, device(EquipmentKind::Pipe, [10, 2, 8], 1));
}

fn device(kind: EquipmentKind, origin: [i32; 3], axis: u8) -> Equipment {
    Equipment {
        id: 1,
        revision: 0,
        kind,
        origin,
        axis,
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
        thermal: kind.has_thermal_control().then(Default::default),
        reading: None,
    }
}

// Controlled contact planes, including deliberate overlaps with the target.
fn face(z: f32) -> CollisionBox {
    CollisionBox {
        min: [10., 2., z - 1.],
        max: [12., 3., z],
    }
}

#[test]
fn empty_snapshot_preserves_world_block_container_and_gather_results() {
    let view = Obstacles::new(&[], &[]).unwrap();
    let mut map = Grid::empty();
    for block in [STONE, CHEST, Shelf.block(PosZ), WATER, GRASS, AIR] {
        map.set(CELL, block);
        for pitch in [0., -0.08] {
            assert_eq!(
                view.target(&map, FEET, 0., pitch),
                equipment::target(&map, FEET, 0., pitch)
            );
            assert_eq!(
                view.target_block(&map, FEET, 0., pitch),
                target_block(&map, FEET, 0., pitch)
            );
            assert_eq!(
                view.targeted_container(&map, FEET, 0., pitch),
                targeted_container(&map, FEET, 0., pitch)
            );
            assert_eq!(
                view.gather_target(&map, FEET, 0., pitch),
                equipment::gather_target(&map, FEET, 0., pitch)
            );
        }
        assert_eq!(
            view.container_reachable(&map, FEET, CELL),
            container_reachable(&map, FEET, CELL)
        );
    }
    pipe(&mut map);
    assert_eq!(view.target(&map, FEET, 0., 0.).unwrap().equipment, Some(1));
}

#[test]
fn diagonal_vehicle_reaches_across_negative_columns_and_unknown_still_blocks() {
    let mut map = Grid::empty();
    assert!(map.apply_chunk([0, 0, -16], &[AIR; 4096]));
    let feet = [0.2, 1., 1.5];
    let block = [0, 2, -3];
    map.set(block, STONE);
    let check = |map: &Grid, yaw| {
        let pose = VehiclePose::new([-0.9, 1.5, -0.2], yaw).unwrap();
        let vehicles = VehicleObstacles::new([(pose, false)]).unwrap();
        Obstacles::new(vehicles.boxes(), &[])
            .unwrap()
            .target_block(map, feet, 0., 0.)
    };
    assert_eq!(
        check(&map, 0.),
        Some(BlockHit {
            position: block,
            normal: [0, 0, 1]
        })
    );
    assert_eq!(check(&map, FRAC_PI_4), None);
    map.unload_column([0, -1]);
    assert_eq!(check(&map, 0.), None);
}

#[test]
fn only_an_occupied_seat_blocks_above_the_chassis() {
    let mut map = Grid::empty();
    map.set(CELL, CHEST);
    let car = VehiclePose::new([10.5, 1., 9.25], 0.).unwrap();
    for occupied in [false, true] {
        let vehicles = VehicleObstacles::new([(car, occupied)]).unwrap();
        let view = Obstacles::new(vehicles.boxes(), &[]).unwrap();
        assert_eq!(
            view.targeted_container(&map, FEET, 0., 0.),
            (!occupied).then_some(CELL)
        );
        assert_eq!(view.container_reachable(&map, FEET, CELL), !occupied);
    }
}

#[test]
fn moving_the_last_resident_restores_the_original_edit_face_without_truncation() {
    let mut map = Grid::empty();
    map.set(CELL, STONE);
    let mut residents = [[11.5, 1., 9.5]; 130];
    residents[129] = BETWEEN;
    let edit = |people: &[[f32; 3]]| {
        Obstacles::new(&[], people)
            .unwrap()
            .target_block(&map, FEET, 0., 0.)
    };
    assert_eq!(edit(&residents), None);
    residents[129] = [10.5, 1., 7.6]; // Behind the front face but ahead of the centre.
    assert_eq!(
        edit(&residents),
        Some(BlockHit {
            position: CELL,
            normal: [0, 0, 1]
        })
    );
    residents.reverse();
    assert!(edit(&residents).is_some());
}

#[test]
fn oblique_dda_ties_block_but_the_next_representable_plane_behind_does_not() {
    let mut map = Grid::empty();
    map.set([11, 2, 7], STONE);
    let aim = |z| {
        Obstacles::new(&[face(z)], &[])
            .unwrap()
            .target(&map, FEET, 0.33, 0.)
    };
    let behind = f32::from_bits(8f32.to_bits() - 1);
    assert_eq!(aim(8.1), None);
    assert_eq!(aim(8.), None);
    assert_eq!(aim(behind).unwrap().position, [11, 2, 7]);
}

#[test]
fn eye_on_a_dynamic_face_blocks_even_a_zero_distance_crosshair_hit() {
    let mut map = Grid::empty();
    map.set([10, 2, 10], STONE);
    let eye = [FEET[0], FEET[1] + EYE_HEIGHT, FEET[2]];
    assert_eq!(equipment::target(&map, FEET, 0., 0.).unwrap().distance, 0.);
    let boxes = [face(eye[2])];
    let view = Obstacles::new(&boxes, &[]).unwrap();
    assert!(!view.blocks_line(eye, eye));
    assert_eq!(view.target(&map, FEET, 0., 0.), None);
}

#[test]
fn half_height_landing_leaves_an_open_ray_over_the_tread() {
    let mut map = Grid::empty();
    map.set(CELL, STONE);
    map.set([10, 2, 9], ROAD_LANDING);
    let boxes = [face(9.)];
    let view = Obstacles::new(&boxes, &[]).unwrap();
    assert_eq!(view.target_block(&map, FEET, 0., 0.), None);
    let low = [10.5, 0.8, 10.5];
    assert_eq!(view.target(&map, low, 0., 0.).unwrap().position, [10, 2, 9]);
}

#[test]
fn thin_pipe_uses_its_actual_surface_and_does_not_fill_gaps() {
    let mut map = Grid::empty();
    pipe(&mut map);
    map.set(CELL, GRASS);
    let through = [10.1, 1., 10.5];
    let aim = |z, feet| {
        Obstacles::new(&[face(z)], &[])
            .unwrap()
            .target(&map, feet, 0., 0.)
    };
    assert_eq!(aim(8.8, FEET), None);
    assert_eq!(aim(8.625, FEET), None);
    let hit = aim(8.6, FEET).unwrap();
    assert_eq!(hit.equipment, Some(1));
    assert_eq!(hit.distance, 1.875);
    assert_eq!(aim(8.6, through), None);
    assert_eq!(aim(7.9, through).unwrap().position, CELL);
    let view = Obstacles::default();
    assert_eq!(view.gather_target(&map, FEET, 0., 0.), None);
    assert_eq!(
        view.gather_target(&map, through, 0., 0.),
        Some((CELL, GRASS))
    );
}

#[test]
fn water_is_only_a_target_for_gather_and_can_hide_a_later_resource() {
    let mut map = Grid::empty();
    map.set(CELL, LEAVES);
    let water = [10, 2, 9];
    map.set(water, WATER);
    let view = Obstacles::default();
    assert_eq!(view.target(&map, FEET, 0., 0.).unwrap().position, CELL);
    let people = [[10.5, 1., 8.5]];
    let between = Obstacles::new(&[], &people).unwrap();
    assert_eq!(
        between.gather_target(&map, FEET, 0., 0.),
        Some((water, WATER))
    );
    assert_eq!(between.target(&map, FEET, 0., 0.), None);
    assert_eq!(
        Obstacles::new(&[face(10.)], &[])
            .unwrap()
            .gather_target(&map, FEET, 0., 0.),
        None
    );
}

#[test]
fn resource_reach_is_inclusive_at_three_metres_and_never_ignores_residents() {
    let mut map = Grid::empty();
    let at_limit = [10.5, 1., 11.];
    let blocked = Obstacles::new(&[], &[BETWEEN]).unwrap();
    for block in [WATER, GRASS, LEAVES, BIRCH_LEAVES, PINE_LEAVES] {
        map.set(CELL, block);
        let view = Obstacles::default();
        assert_eq!(
            view.gather_target(&map, at_limit, 0., 0.),
            Some((CELL, block))
        );
        assert_eq!(view.gather_target(&map, [10.5, 1., 11.001], 0., 0.), None);
        assert_eq!(blocked.gather_target(&map, at_limit, 0., 0.), None);
    }
}

#[test]
fn direct_container_access_checks_reach_and_current_sight_without_aim() {
    let mut map = Grid::empty();
    map.set(CELL, CHEST);
    let feet = [10.5, 2.5 - EYE_HEIGHT, 11.];
    let clear = Obstacles::default();
    assert!(clear.container_reachable(&map, feet, CELL));
    assert!(!clear.container_reachable(&map, [10.5, feet[1], 11.001], CELL));
    assert!(!Obstacles::new(&[], &[BETWEEN])
        .unwrap()
        .container_reachable(&map, feet, CELL));
    // The horizontal crosshair is covered but the line to the centre slopes below the feet.
    let people = [[10.5, 2.57, 9.5]];
    let view = Obstacles::new(&[], &people).unwrap();
    assert!(view.container_reachable(&map, FEET, CELL));
    assert_eq!(view.targeted_container(&map, FEET, 0., 0.), None);
    map.set([10, 2, 9], STONE);
    assert!(!clear.container_reachable(&map, feet, CELL));
}

#[test]
fn shelf_gap_exposes_the_chest_but_a_blocked_ray_cannot_select_either() {
    let mut map = Grid::empty();
    map.set(CELL, CHEST);
    let shelf = [10, 2, 8];
    map.set(shelf, Shelf.block(PosZ));
    let view = Obstacles::default();
    assert_eq!(view.targeted_container(&map, FEET, 0., 0.), Some(CELL));
    let level = [10.5, 2.66 - EYE_HEIGHT, 10.5];
    assert_eq!(view.targeted_container(&map, level, 0., 0.), Some(shelf));
    let blocked = Obstacles::new(&[], &[BETWEEN]).unwrap();
    for feet in [FEET, level] {
        assert_eq!(blocked.targeted_container(&map, feet, 0., 0.), None);
    }
}

#[test]
fn shelf_requires_one_part_visible_past_both_tread_and_resident() {
    let mut map = Grid::empty();
    map.set(CELL, Shelf.block(PosZ));
    let feet = [10.5, 2.5 - EYE_HEIGHT, 10.5];
    let people = [[10.5, 2.5, 9.5]];
    let view = Obstacles::new(&[], &people).unwrap();
    // Lower shelves pass below the resident. The landing then hides the
    // lower shelves, leaving only parts behind the resident statically visible.
    assert!(view.container_reachable(&map, feet, CELL));
    map.set([10, 2, 8], ROAD_LANDING);
    assert!(container_reachable(&map, feet, CELL));
    assert!(!view.container_reachable(&map, feet, CELL));
}

#[test]
fn dynamic_segment_matches_vehicle_contact_rules_and_composes_with_static_visibility() {
    let mut map = Grid::empty();
    let car = VehiclePose::new([10.5, 2., 8.], 0.).unwrap();
    let vehicles = VehicleObstacles::new([(car, false)]).unwrap();
    let view = Obstacles::new(vehicles.boxes(), &[]).unwrap();
    let a = [10.5, 2.5, 10.5];
    let edge = [10.5, 2.5, car.bounds().max[2]];
    for (from, to, expected) in [
        (a, a, false),
        (edge, edge, false),
        (edge, a, true),
        (a, edge, false),
        (a, [10.5, 2.5, edge[2] - 0.00005], false),
        (a, [10.5, 2.5, edge[2] - 0.001], true),
    ] {
        assert_eq!(view.blocks_line(from, to), expected);
        assert_eq!(view.blocks_line(from, to), vehicles.blocks_line(from, to));
    }
    let b = [10.5, 2.5, 7.5];
    let resident = Obstacles::new(&[], &[BETWEEN]).unwrap();
    assert!(clear_line_grid(a, b, &map));
    assert!(resident.blocks_line(a, b));
    assert!(resident.blocks_line(b, a));
    map.set([10, 2, 9], STONE);
    assert!(!clear_line_grid(a, b, &map));
    assert!(!Obstacles::default().blocks_line(a, b));
}

#[test]
fn malformed_snapshots_and_invalid_endpoints_fail_closed() {
    let mut map = Grid::empty();
    map.set(CELL, CHEST);
    let view = Obstacles::default();
    for bad in [f32::NAN, f32::INFINITY, f32::NEG_INFINITY, f32::MAX] {
        let p = [bad, 1., 9.];
        assert!(Obstacles::new(&[], &[BETWEEN, p]).is_none());
        assert!(Obstacles::new(&[face(bad)], &[]).is_none());
        assert!(view.blocks_line(p, FEET));
        assert!(view.blocks_line(FEET, p));
        assert!(!view.container_reachable(&map, p, CELL));
        assert_eq!(view.target(&map, p, 0., 0.), None);
        assert_eq!(view.gather_target(&map, FEET, bad, 0.), None);
        assert_eq!(view.targeted_container(&map, FEET, 0., bad), None);
    }
    assert!(!view.container_reachable(&map, FEET, [i32::MAX; 3]));
    for max in [7., 6.] {
        assert!(Obstacles::new(
            &[CollisionBox {
                max: [12., 3., max],
                ..face(8.)
            }],
            &[]
        )
        .is_none());
    }
}

const PORT_FEET: [f32; 3] = [11., 2.5 - EYE_HEIGHT, 5.5];
const TANK_FEET: [f32; 3] = [11., 3.75 - EYE_HEIGHT, 6.5];
const OUTLET: PipeAnchor = PipeAnchor {
    id: 1,
    revision: (1 << 53) + 7,
    port: 1,
};

fn anchor_grid(kind: EquipmentKind) -> Grid {
    let mut map = Grid::empty();
    let mut machine = device(kind, [6, 2, 5], 0);
    machine.revision = OUTLET.revision;
    assert!(machine.valid());
    map.equipment.insert(machine.id, machine);
    map
}

fn west(map: &Grid, feet: [f32; 3], view: Obstacles<'_>) -> Result<PipeAnchor, String> {
    resolve_anchor_with_obstacles(map, feet, -FRAC_PI_2, 0., view)
}

#[test]
fn legacy_pipe_preserves_axis_port_revision_and_inclusive_reach() {
    let mut map = anchor_grid(EquipmentKind::Pipe);
    assert_eq!(map.equipment[&1].pipe_ends, None);
    let view = Obstacles::new(&[], &[]).unwrap();
    let feet = [11.5, PORT_FEET[1], 5.5];
    assert_eq!(resolve_anchor(&map, feet, -FRAC_PI_2, 0.), Ok(OUTLET));
    assert_eq!(west(&map, feet, view), Ok(OUTLET));
    assert!(west(&map, [11.501, feet[1], feet[2]], view).is_err());
    map.equipment.get_mut(&1).unwrap().revision += 1;
    let changed = PipeAnchor {
        revision: OUTLET.revision + 1,
        ..OUTLET
    };
    assert_eq!(west(&map, feet, view), Ok(changed));
    assert_eq!(resolve_anchor(&map, feet, -FRAC_PI_2, 0.), Ok(changed));
    map.set([9, 2, 5], STONE);
    assert_eq!(
        west(&map, feet, view),
        resolve_anchor(&map, feet, -FRAC_PI_2, 0.)
    );
    assert!(west(&map, feet, view).is_err());
}

#[test]
fn chassis_seated_driver_and_resident_each_block_the_pipe_crosshair() {
    let map = anchor_grid(EquipmentKind::Pipe);
    for (floor, occupied, blocked) in [(1., false, false), (1., true, true), (1.5, false, true)] {
        let pose = VehiclePose::new([9., floor, 5.5], 0.).unwrap();
        let cars = VehicleObstacles::new([(pose, occupied)]).unwrap();
        let view = Obstacles::new(cars.boxes(), &[]).unwrap();
        assert_eq!(
            view.target(&map, PORT_FEET, -FRAC_PI_2, 0.).is_none(),
            blocked
        );
        assert_eq!(west(&map, PORT_FEET, view).is_err(), blocked);
    }
    let people = [[9., 1., 5.5]];
    let view = Obstacles::new(&[], &people).unwrap();
    assert_eq!(view.target(&map, PORT_FEET, -FRAC_PI_2, 0.), None);
    assert!(west(&map, PORT_FEET, view).is_err());
    assert_eq!(west(&map, PORT_FEET, Obstacles::default()), Ok(OUTLET));
}

#[test]
fn clear_port_segment_cannot_bypass_a_blocked_tank_crosshair() {
    let map = anchor_grid(EquipmentKind::Tank);
    let people = [[9.5, 3.5, 6.5]];
    let view = Obstacles::new(&[], &people).unwrap();
    let port = equipment::ports(&map.equipment[&1])[1].position;
    assert!(!view.blocks_line([11., 3.75, 6.5], port));
    assert_eq!(west(&map, TANK_FEET, Obstacles::default()), Ok(OUTLET));
    assert_eq!(view.target(&map, TANK_FEET, -FRAC_PI_2, 0.), None);
    assert!(west(&map, TANK_FEET, view).is_err());
}

#[test]
fn visible_tank_shell_does_not_expose_a_lower_port_behind_an_actor_or_car() {
    let map = anchor_grid(EquipmentKind::Tank);
    let eye = [11., 3.75, 6.5];
    let port = equipment::ports(&map.equipment[&1])[1].position;
    assert_eq!(port, [8., 2.5, 5.5]);
    let check = |view: Obstacles<'_>, blocked| {
        let hit = view.target(&map, TANK_FEET, -FRAC_PI_2, 0.).unwrap();
        assert_eq!(hit.equipment, Some(1));
        assert_eq!(view.blocks_line(eye, port), blocked);
        if blocked {
            assert!(west(&map, TANK_FEET, view).is_err());
        } else {
            assert_eq!(west(&map, TANK_FEET, view), Ok(OUTLET));
        }
    };
    check(Obstacles::default(), false);
    // The ray stays at y=3.75. The eye-to-port segment crosses y=3.125 at x=9.5.
    for (floor, occupied, blocked) in [(1.5, false, false), (1.5, true, true), (2., false, true)] {
        let car = VehiclePose::new([9.5, floor, 6.], 0.).unwrap();
        let cars = VehicleObstacles::new([(car, occupied)]).unwrap();
        check(Obstacles::new(cars.boxes(), &[]).unwrap(), blocked);
    }
    check(Obstacles::new(&[], &[[9.5, 1.5, 6.]]).unwrap(), true);
    check(Obstacles::new(&[], &[[9.5, 1.5, 7.]]).unwrap(), false);
}

#[test]
fn blocked_best_port_never_redirects_to_another_free_circuit() {
    let map = anchor_grid(EquipmentKind::HeatExchanger);
    let feet = [11., PORT_FEET[1], 6.25];
    let eye = [11., 2.5, 6.25];
    let ports = equipment::ports(&map.equipment[&1]);
    let people = [[9., 1., 5.75]];
    let view = Obstacles::new(&[], &people).unwrap();
    assert_eq!(west(&map, feet, Obstacles::default()), Ok(OUTLET));
    assert_eq!(
        view.target(&map, feet, -FRAC_PI_2, 0.).unwrap().equipment,
        Some(1)
    );
    assert!(view.blocks_line(eye, ports[1].position));
    assert!(!view.blocks_line(eye, ports[3].position));
    assert!(west(&map, feet, view).is_err());
    // Both front ports are in range. Only a deliberate change of aim may pick port 3.
    let yaw = -FRAC_PI_2 - 0.35;
    assert_eq!(
        resolve_anchor_with_obstacles(&map, feet, yaw, 0., view),
        Ok(PipeAnchor { port: 3, ..OUTLET })
    );
    let tie = [11., feet[1], 6.5];
    assert_eq!(west(&map, tie, Obstacles::default()), Ok(OUTLET));
}

#[test]
fn visible_tank_keeps_outward_free_port_and_reach_checks() {
    let mut map = anchor_grid(EquipmentKind::Tank);
    let people = [[10., 1., 8.]];
    let view = Obstacles::new(&[], &people).unwrap();
    let side = [7., PORT_FEET[1], 9.];
    assert_eq!(view.target(&map, side, 0., 0.).unwrap().equipment, Some(1));
    assert!(resolve_anchor_with_obstacles(&map, side, 0., 0., view).is_err());
    // The curved shell is within 4.5 m but the lower nozzle is not.
    let far = [12.25, TANK_FEET[1], 6.5];
    assert_eq!(
        view.target(&map, far, -FRAC_PI_2, 0.).unwrap().equipment,
        Some(1)
    );
    assert!(west(&map, far, view).is_err());
    let near = [10., PORT_FEET[1], 6.5];
    assert_eq!(west(&map, near, view), Ok(OUTLET));
    let connection = Equipment {
        id: 2,
        ..device(EquipmentKind::Pipe, [8, 2, 5], 0)
    };
    map.equipment.insert(2, connection);
    let ports = equipment::ports(&map.equipment[&1]);
    assert!(map.equipment.port_connected(1, ports[1]));
    assert!(!map.equipment.port_connected(1, ports[0]));
    assert_eq!(
        view.target(&map, near, -FRAC_PI_2, 0.).unwrap().equipment,
        Some(1)
    );
    // The back port is free and in range but faces away from the viewer.
    assert!(west(&map, near, view).is_err());
    assert!(resolve_anchor(&map, near, -FRAC_PI_2, 0.).is_err());
}

#[test]
fn aim_distinguishes_open_air_unknown_and_exact_contact_boundaries() {
    use crate::RADIUS;
    use exa_model::BLOCK_REACH;
    let mut map = Grid::empty();
    let view = Obstacles::default();
    let enemy = |z| [10.5, 1., z - RADIUS];
    let aim = view.aim(&map, FEET, 0., 0.).unwrap();
    assert_eq!(aim.surface, None);
    assert_eq!(aim.actor_distance(enemy(6.)), Some(BLOCK_REACH));
    assert_eq!(aim.actor_distance(enemy(5.999)), None);
    assert_eq!(aim.actor_distance(FEET), Some(0.));
    assert_eq!(aim.actor_distance([f32::NAN; 3]), None);
    assert!(view.aim(&map, FEET, 0., f32::NAN).is_none());
    for block in [STONE, 255] {
        map.set(CELL, block);
        let aim = view.aim(&map, FEET, 0., 0.).unwrap();
        assert_eq!(aim.surface.is_some(), block == STONE);
        assert_eq!(aim.actor_distance(enemy(8.)), None);
        assert_eq!(aim.actor_distance(enemy(7.)), None);
        assert!(aim.actor_distance(enemy(8.01)).is_some());
    }
    let feet = [10.5, 1., 1.5];
    assert_eq!(
        view.aim(&map, feet, 0., 0.)
            .unwrap()
            .actor_distance(enemy(-1.)),
        None
    );
    assert!(map.apply_chunk([0, 0, -16], &[AIR; 4096]));
    assert_eq!(
        view.aim(&map, feet, 0., 0.)
            .unwrap()
            .actor_distance(enemy(-1.)),
        Some(2.5)
    );
}

#[test]
fn aim_shares_surfaces_and_water_with_interactions_but_respects_nearer_obstacles() {
    let mut map = Grid::empty();
    map.set(CELL, CHEST);
    map.set([10, 2, 9], WATER);
    let residents = [BETWEEN];
    let vehicles = [face(9.)];
    let empty = Obstacles::default();
    for view in [
        empty,
        Obstacles::new(&vehicles, &[]).unwrap(),
        Obstacles::new(&[], &residents).unwrap(),
    ] {
        for pitch in [0., -0.1, 0.4] {
            let aim = view.aim(&map, FEET, 0., pitch).unwrap();
            assert_eq!(aim.surface, view.target(&map, FEET, 0., pitch));
            assert_eq!(aim.gather, view.gather_target(&map, FEET, 0., pitch));
            assert_eq!(aim.static_surface, empty.target(&map, FEET, 0., pitch));
        }
        let aim = view.aim(&map, FEET, 0., 0.).unwrap();
        assert_eq!(
            aim.actor_distance([10.5, 1., 8.5]).is_some(),
            view.is_empty()
        );
        assert!(aim.actor_distance([10.5, 1., 10.]).is_some());
    }
    let view = Obstacles::new(&[], &residents).unwrap();
    assert_eq!(
        view.aim(&map, FEET, 0., 0.)
            .unwrap()
            .actor_distance(BETWEEN),
        None
    );
    pipe(&mut map);
    let aim = empty.aim(&map, FEET, 0., 0.).unwrap();
    assert_eq!(aim.surface.unwrap().equipment, Some(1));
    assert_eq!(aim.actor_distance([10.5, 1., 8.]), None);
    assert!(aim.actor_distance(BETWEEN).is_some());
    let through = empty.aim(&map, [10.1, 1., 10.5], 0., 0.).unwrap();
    assert!(through.actor_distance([10.1, 1., 8.]).is_some());
}
