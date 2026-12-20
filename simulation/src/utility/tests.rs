use super::{water_connection, WaterConnection, WaterConnectionError::*};
use crate::grid::Grid;
use exa_model::{
    block::{AIR, STONE, WATER},
    Equipment, EquipmentKind,
    EquipmentKind::*,
    TankSize, WORLD_LIMIT,
};

fn device(id: u64, kind: EquipmentKind, origin: [i32; 3]) -> Equipment {
    Equipment {
        id,
        revision: 1,
        kind,
        origin,
        axis: 0,
        pipe_ends: None,
        tank_size: None,
        column_design: None,
        contents: vec![],
        internal_energy_j: 0.0,
        enabled: false,
        unit_enabled: false,
        utility: kind.initial_utility(),
        opening: 1.0,
        pump_reversed: false,
        thermal: kind.has_thermal_control().then(Default::default),
        reading: None,
    }
}

fn add(grid: &mut Grid, d: Equipment) {
    assert!(d.valid() && !grid.equipment.conflicts(&d));
    assert!(grid.equipment.insert(d.id, d).is_none());
}

fn load(grid: &mut Grid, cell: [i32; 3]) {
    assert!(grid.apply_chunk(Grid::origin(cell), &[AIR; 4096]));
}

#[test]
fn every_tank_size_reaches_all_four_bottom_edges_across_negative_seams() {
    let mut grid = Grid::unknown();
    for x in [-32, -16] {
        for z in [-32, -16] {
            load(&mut grid, [x, 0, z]);
        }
    }
    for diameter in 2..=6 {
        for height in 3..=12 {
            let mut tank = device(42, Tank, [-17, 2, -17]);
            tank.tank_size = Some(TankSize { diameter, height });
            add(&mut grid, tank);
            let end = -17 + i32::from(diameter);
            for origin in [
                [-18, 2, end - 1],
                [end, 2, end - 1],
                [end - 1, 2, -18],
                [end - 1, 2, end],
            ] {
                assert_eq!(
                    water_connection(&grid, WaterPurifier, origin),
                    Ok(WaterConnection {
                        tank_id: 42,
                        source: None
                    })
                );
                let [x, _, z] = origin;
                assert_eq!(
                    water_connection(&grid, WaterPurifier, [x, 3, z]),
                    Err(MissingTank)
                );
            }
            for origin in [[end, 2, end], [end + 1, 2, end - 1], [-17, 1, -17]] {
                assert_eq!(
                    water_connection(&grid, WaterPurifier, origin),
                    Err(MissingTank)
                );
            }
            grid.equipment.remove(&42);
        }
    }
}

#[test]
fn only_atmospheric_tanks_count_and_replacement_changes_the_target_immediately() {
    let mut grid = Grid::empty();
    let p = [8, 2, 8];
    add(&mut grid, device(1, WaterPurifier, p));
    add(&mut grid, device(2, Vessel, [6, 2, 8]));
    add(&mut grid, device(3, Reboiler, [9, 2, 8]));
    add(&mut grid, device(4, Pump, [8, 2, 7]));
    assert_eq!(water_connection(&grid, WaterPurifier, p), Err(MissingTank));
    for kind in [Tank, Vessel, Reboiler, Cable, Generator, Pump] {
        assert_eq!(water_connection(&grid, kind, p), Err(WrongKind));
    }
    grid.equipment.remove(&2);
    add(&mut grid, device(20, Tank, [6, 2, 8]));
    let target = |g: &Grid| water_connection(g, WaterPurifier, p).map(|link| link.tank_id);
    assert_eq!(target(&grid), Ok(20));
    grid.equipment.remove(&3);
    add(&mut grid, device(10, Tank, [9, 2, 8]));
    assert_eq!(target(&grid), Err(AmbiguousTank));
    grid.equipment.remove(&20);
    assert_eq!(target(&grid), Ok(10));
    grid.equipment.remove(&10);
    assert_eq!(target(&grid), Err(MissingTank));
    add(&mut grid, device(99, Tank, [9, 2, 8]));
    assert_eq!(target(&grid), Ok(99));
}

#[test]
fn intake_accepts_each_level_and_bank_direction_with_clear_access_only() {
    let p = [8, 2, 8];
    for [dx, dz] in [[-1, 0], [1, 0], [0, -1], [0, 1]] {
        let mut grid = Grid::empty();
        let side = [8 + dx, 2, 8 + dz];
        let bank = [8 + dx, 1, 8 + dz];
        let opposite = [if dx > 0 { 6 } else { 9 }, 2, 8];
        add(&mut grid, device(7, Tank, opposite));
        let source = |g: &Grid| water_connection(g, WaterIntake, p).map(|link| link.source);
        grid.set([9, 2, 7], WATER);
        grid.set([7, 1, 7], WATER);
        grid.set([8, 3, 8], WATER);
        grid.set([8, 0, 8], WATER);
        assert_eq!(source(&grid), Err(MissingWater));
        grid.set(bank, WATER);
        assert_eq!(source(&grid), Ok(Some(bank)));
        grid.set(side, STONE);
        assert_eq!(source(&grid), Err(MissingWater));
        grid.set(side, AIR);
        add(&mut grid, device(8, Cable, side));
        assert_eq!(source(&grid), Err(MissingWater));
        grid.equipment.remove(&8);
        assert_eq!(source(&grid), Ok(Some(bank)));
        grid.set(side, WATER);
        assert_eq!(source(&grid), Ok(Some(side)));
        grid.set(bank, AIR);
        assert_eq!(source(&grid), Ok(Some(side)));
    }
}

#[test]
fn preview_and_installed_intake_choose_the_same_water_without_consuming_it() {
    let mut grid = Grid::empty();
    let p = [10, 1, 10];
    add(&mut grid, device(20, Tank, [11, 1, 10]));
    grid.set([10, 1, 9], WATER);
    grid.set([9, 1, 10], WATER);
    grid.set([10, 0, 10], WATER);
    let expected = Ok(WaterConnection {
        tank_id: 20,
        source: Some([10, 0, 10]),
    });
    assert_eq!(water_connection(&grid, WaterIntake, p), expected);
    add(&mut grid, device(21, WaterIntake, p));
    let before = grid.clone();
    let intake = &grid.equipment[&21];
    assert_eq!(
        water_connection(&grid, intake.kind, intake.origin),
        expected
    );
    assert_eq!(grid, before);
    grid.set([10, 0, 10], AIR);
    assert_eq!(
        water_connection(&grid, WaterIntake, p).unwrap().source,
        Some([9, 1, 10])
    );
}

#[test]
fn unknown_neighbor_prevents_assignment_even_with_known_tank_and_water() {
    let mut grid = Grid::unknown();
    let p = [-16, 2, -3];
    let query = |g: &Grid| water_connection(g, WaterIntake, p).map(|link| link.tank_id);
    assert_eq!(query(&grid), Err(UnknownArea));
    load(&mut grid, p);
    grid.set([-16, 1, -3], WATER);
    add(&mut grid, device(4, Tank, [-15, 2, -3]));
    assert_eq!(query(&grid), Err(UnknownArea));
    load(&mut grid, [-17, 2, -3]);
    assert_eq!(query(&grid), Ok(4));
    grid.unload_column([-2, -1]);
    assert_eq!(query(&grid), Err(UnknownArea));
    load(&mut grid, [-17, 2, -3]);
    add(&mut grid, device(5, Tank, [-18, 2, -3]));
    assert_eq!(query(&grid), Err(AmbiguousTank));
    grid.equipment.remove(&4);
    assert_eq!(query(&grid), Ok(5));
    grid.unload_column([-2, -1]);
    assert_eq!(query(&grid), Err(UnknownArea));
    load(&mut grid, [-17, 2, -3]);
    assert_eq!(query(&grid), Ok(5));
}

#[test]
fn only_intakes_need_water_and_known_water_suffices_across_vertical_seams() {
    let mut grid = Grid::unknown();
    let p = [15, 16, 5];
    let side = [16, 16, 5];
    let bank = [16, 15, 5];
    load(&mut grid, p);
    load(&mut grid, side);
    add(&mut grid, device(2, Tank, [13, 16, 5]));
    let intake = |g: &Grid| water_connection(g, WaterIntake, p).map(|link| link.source);
    assert_eq!(
        water_connection(&grid, WaterPurifier, p).unwrap().source,
        None
    );
    assert_eq!(intake(&grid), Err(UnknownArea));
    grid.set(side, WATER);
    assert_eq!(intake(&grid), Ok(Some(side)));
    grid.set(side, AIR);
    load(&mut grid, bank);
    grid.set(bank, WATER);
    assert_eq!(intake(&grid), Ok(Some(bank)));
    grid.unload_column([1, 0]);
    load(&mut grid, side);
    load(&mut grid, [15, 15, 5]);
    assert_eq!(intake(&grid), Err(UnknownArea));
    grid.set(side, STONE);
    assert_eq!(intake(&grid), Err(MissingWater));
    grid.set(side, AIR);
    load(&mut grid, bank);
    assert_eq!(intake(&grid), Err(MissingWater));
    grid.set(bank, WATER);
    assert_eq!(intake(&grid), Ok(Some(bank)));
}

#[test]
fn world_edges_cannot_hide_a_tank_or_supply_water() {
    for edge in [-WORLD_LIMIT, WORLD_LIMIT - 1] {
        let mut grid = Grid::unknown();
        let p = [edge, 1, edge];
        load(&mut grid, p);
        let tank = if edge < 0 {
            [edge + 1, 1, edge]
        } else {
            [edge - 2, 1, edge - 1]
        };
        add(&mut grid, device(1, Tank, tank));
        assert_eq!(water_connection(&grid, WaterIntake, p), Err(MissingWater));
        grid.set([edge, 0, edge], WATER);
        assert_eq!(water_connection(&grid, WaterIntake, p).unwrap().tank_id, 1);
    }
    let grid = Grid::unknown();
    for p in [[i32::MIN, 2, 0], [0, 2, i32::MAX], [0, i32::MIN, 0]] {
        assert_eq!(water_connection(&grid, WaterIntake, p), Err(OutOfBounds));
    }
}
