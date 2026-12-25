use super::*;
use crate::process::{drain_water, fill_water, solve};
use exa_model::TankSize;

fn tank() -> Equipment {
    Equipment {
        id: 1,
        revision: 37,
        kind: EquipmentKind::Tank,
        origin: [0, 10, 0],
        axis: 0,
        pipe_ends: None,
        tank_size: None,
        column_design: None,
        contents: vec![],
        internal_energy_j: 0.0,
        enabled: false,
        unit_enabled: false,
        utility: None,
        opening: 0.7,
        pump_reversed: false,
        thermal: None,
        reading: None,
    }
}

fn refreshed(tank: Equipment) -> Equipment {
    let measured = solve(&[tank], 0.2).unwrap().devices.remove(0);
    let reading = measured.reading.as_ref().unwrap();
    assert_eq!(reading.status, "disconnected");
    assert!(reading.temperature_k.is_some());
    measured
}

fn close(actual: f64, expected: f64, tolerance: f64) {
    assert!(
        (actual - expected).abs() <= tolerance,
        "{actual} vs {expected} ±{tolerance}"
    );
}

fn liters(tank: &Equipment) -> f64 {
    tank.contents.first().map_or(0.0, |c| c.moles * 0.01801528)
}

fn temperature(tank: &Equipment) -> f64 {
    273.15 + tank.internal_energy_j / (4180.0 * liters(tank))
}

// Integrate the weight of the layer added or removed, independently of
// stored_energy_j, using the mean of the initial and final free surfaces.
fn audit(
    before: &Equipment,
    after: &Equipment,
    transfer: WaterExchange,
    signed_l: f64,
    kelvin: f64,
) {
    let size = before.tank_size_or_default();
    let area = std::f64::consts::PI * (0.5 * f64::from(size.diameter) - 0.1).powi(2);
    let height = f64::from(before.origin[1]) + (liters(before) + liters(after)) / (2000.0 * area);
    let heat = signed_l * 4180.0 * (kelvin - 273.15);
    let total = heat + signed_l * 9.80665 * height;
    close(transfer.liters, signed_l.abs(), 1e-10);
    close(transfer.moles * 0.01801528, signed_l.abs(), 1e-10);
    close(liters(after) - liters(before), signed_l, 1e-10);
    close(
        after.internal_energy_j - before.internal_energy_j,
        heat,
        1e-4,
    );
    close(transfer.energy_j, total.abs(), 1e-4);
    assert!(transfer.energy_j > 0.0);
    let mut expected = before.clone();
    expected.contents.clone_from(&after.contents);
    expected.internal_energy_j = after.internal_energy_j;
    expected.reading = None;
    assert_eq!(after, &expected);
}

#[test]
fn repeated_half_liter_bottom_draws_finish_the_batch_at_both_temperature_limits() {
    for kelvin in [273.15, 293.15, 373.15] {
        let mut t = tank();
        let mut supplied = [0.0, 0.0];
        for _ in 0..10 {
            let added = fill_water_up_to(&mut t, 10.0, kelvin).unwrap();
            supplied[0] += added.moles;
            supplied[1] += added.energy_j;
        }
        t = refreshed(t);
        let mut removed = [0.0, 0.0];
        for i in 1..=200 {
            let previous = t.clone();
            let out = withdraw_water_exact(&mut t, 0.5).unwrap();
            audit(&previous, &t, out, -0.5, kelvin);
            removed[0] += out.moles;
            removed[1] += out.energy_j;
            if i < 200 {
                close(temperature(&t), kelvin, 1e-10);
            }
        }
        assert!(t.contents.is_empty());
        assert_eq!(t.internal_energy_j, 0.0);
        close(supplied[0], removed[0], 1e-9);
        close(supplied[1], removed[1], 1e-6);
        assert!(withdraw_water_exact(&mut t, 0.5).is_err());
    }
}

#[test]
fn ten_liter_supply_stops_at_the_real_capacity_including_the_last_fraction() {
    for (size, height) in [
        (None, 1),
        (
            Some(TankSize {
                diameter: 6,
                height: 12,
            }),
            116,
        ),
    ] {
        let mut t = tank();
        t.tank_size = size;
        t.origin[1] = height;
        let capacity = tank_capacity_m3(&t) * 1000.0;
        let whole = (capacity / 10.0).floor() as usize;
        for _ in 0..whole {
            let added = fill_water_up_to(&mut t, 10.0, 373.15).unwrap();
            assert_eq!(added.liters, 10.0);
        }
        t = refreshed(t);
        let previous = t.clone();
        let tail = fill_water_up_to(&mut t, 10.0, 373.15).unwrap();
        assert!(tail.liters > 0.0 && tail.liters < 10.0);
        assert!(tail.liters <= (tank_capacity_m3(&previous) - volume(&previous)) * 1000.0);
        audit(&previous, &t, tail, capacity - 10.0 * whole as f64, 373.15);
        close(liters(&t), capacity, 1e-10);
        assert!(liters(&t) / 1000.0 <= tank_capacity_m3(&t));
        t = refreshed(t);
        let full = t.clone();
        assert!(fill_water_up_to(&mut t, 10.0, 273.15).is_err());
        assert_eq!(t, full);
        let out = withdraw_water_exact(&mut t, 0.5).unwrap();
        audit(&full, &t, out, -0.5, 373.15);
        close(temperature(&t), 373.15, 1e-8);
    }
}

#[test]
fn every_tank_size_caps_large_supply_and_drains_the_measured_inventory() {
    for diameter in 2..=6 {
        for height in 3..=12 {
            let mut t = tank();
            t.tank_size = Some(TankSize { diameter, height });
            let capacity = tank_capacity_m3(&t);
            let added = fill_water_up_to(&mut t, f64::MAX, 273.15).unwrap();
            assert!(volume(&t) <= capacity);
            close(added.liters, capacity * 1000.0, 2e-10);
            let mut full = refreshed(t);
            let mut legacy = full.clone();
            assert!(fill_water_up_to(&mut full, 1.0, 300.0).is_err());
            assert_eq!(full, legacy);
            let available = liters(&full);
            let out = withdraw_water_exact(&mut full, available).unwrap();
            assert_eq!((out.moles, out.energy_j), drain_water(&mut legacy).unwrap());
            assert_eq!(full, legacy);
        }
    }
}

#[test]
fn mixture_and_bottom_drain_match_legacy_energy_and_preserve_equipment() {
    for height in [2, 100] {
        let mut t = tank();
        t.origin[1] = height;
        t.tank_size = Some(TankSize {
            diameter: 4,
            height: 6,
        });
        fill_water(&mut t, 1.0, 273.15).unwrap();
        t = refreshed(t);
        let cold = t.clone();
        let added = fill_water_up_to(&mut t, 3.0, 373.15).unwrap();
        audit(&cold, &t, added, 3.0, 373.15);
        close(temperature(&t), 348.15, 1e-12);
        t = refreshed(t);
        let mixed = t.clone();
        let out = withdraw_water_exact(&mut t, 0.5).unwrap();
        audit(&mixed, &t, out, -0.5, 348.15);
        close(temperature(&t), 348.15, 1e-12);
        let mut legacy = t.clone();
        let all = liters(&t);
        let last = withdraw_water_exact(&mut t, all).unwrap();
        assert_eq!(
            (last.moles, last.energy_j),
            drain_water(&mut legacy).unwrap()
        );
        assert_eq!(t, legacy);
    }
}

#[test]
fn no_shortage_allowance_or_rounding_away_a_remainder() {
    let mut t = tank();
    fill_water(&mut t, 0.5, 300.0).unwrap();
    t = refreshed(t);
    let mut short = t.clone();
    short.contents[0].moles = short.contents[0].moles.next_down();
    let before = short.clone();
    for _ in 0..3 {
        assert!(withdraw_water_exact(&mut short, 0.5).is_err());
        assert_eq!(short, before);
    }
    t.contents[0].moles += 1e-10;
    let remaining = water_moles(&t) - 0.5 / WATER_MOLAR_MASS_KG;
    let initial_k = temperature(&t);
    withdraw_water_exact(&mut t, 0.5).unwrap();
    assert_eq!(water_moles(&t), remaining);
    close(temperature(&t), initial_k, 1e-12);
    assert!(withdraw_water_exact(&mut t, 0.5).is_err());
}

#[test]
fn bad_requests_preserve_existing_reading_and_inventory() {
    let mut t = tank();
    fill_water(&mut t, 6000.0, 300.0).unwrap();
    t = refreshed(t);
    let before = t.clone();
    for dose in [
        0.0,
        -1.0,
        f64::NAN,
        f64::INFINITY,
        f64::MIN_POSITIVE,
        f64::EPSILON,
        1e-10,
    ] {
        assert!(fill_water_up_to(&mut t, dose, 300.0).is_err());
        assert!(withdraw_water_exact(&mut t, dose).is_err());
        assert_eq!(t, before);
    }
    for k in [
        273.15_f64.next_down(),
        373.15_f64.next_up(),
        f64::NAN,
        f64::INFINITY,
    ] {
        assert!(fill_water_up_to(&mut t, 1.0, k).is_err());
        assert_eq!(t, before);
    }
    assert!(withdraw_water_exact(&mut t, 6001.0).is_err());
    assert_eq!(t, before);
}

#[test]
fn other_devices_non_water_and_invalid_facts_are_never_repaired_or_replaced() {
    let mut t = tank();
    fill_water(&mut t, 1.0, 300.0).unwrap();
    let t = refreshed(t);
    let reject = |mut d: Equipment| {
        let before = d.clone();
        assert!(fill_water_up_to(&mut d, 1.0, 300.0).is_err());
        assert_eq!(d, before);
        assert!(withdraw_water_exact(&mut d, 0.5).is_err());
        assert_eq!(d, before);
    };
    for material in [crate::thermo::MATERIAL_IDS[0], "future:unknown"] {
        let mut other = t.clone();
        other.contents[0].material = material.into();
        reject(other);
    }
    for kind in [
        EquipmentKind::Vessel,
        EquipmentKind::Pipe,
        EquipmentKind::Pump,
    ] {
        reject(Equipment { kind, ..tank() });
    }
    for energy in [-1.0, 500_000.0, f64::INFINITY] {
        reject(Equipment {
            internal_energy_j: energy,
            ..t.clone()
        });
    }
    reject(Equipment {
        contents: vec![],
        ..t.clone()
    });
    reject(Equipment { id: 0, ..t.clone() });
    for amount in [-1.0, 0.0, 1e9, f64::INFINITY] {
        let mut bad = t.clone();
        bad.contents[0].moles = amount;
        reject(bad);
    }
}

#[test]
fn existing_pump_still_respects_the_nozzle_after_external_transfers() {
    let mut source = tank();
    fill_water_up_to(&mut source, 100.0, 300.0).unwrap();
    withdraw_water_exact(&mut source, 0.5).unwrap();
    let pump = Equipment {
        id: 2,
        kind: EquipmentKind::Pump,
        enabled: true,
        origin: [2, 10, 0],
        ..tank()
    };
    let sink = Equipment {
        id: 3,
        origin: [3, 10, 0],
        ..tank()
    };
    let mut circuit = [source, pump, sink];
    let blocked = solve(&circuit, 0.2).unwrap();
    assert_eq!(blocked.devices[0].reading.as_ref().unwrap().status, "idle");
    assert_eq!(water_moles(&blocked.devices[0]), water_moles(&circuit[0]));
    assert_eq!(water_moles(&blocked.devices[2]), 0.0);
    fill_water_up_to(&mut circuit[0], 3000.0, 300.0).unwrap();
    let running = solve(&circuit, 0.2).unwrap();
    assert!(water_moles(&running.devices[2]) > 0.0);
    assert!(running.pump_work_j > 0.0);
    close(
        liters(&running.devices[0]) + liters(&running.devices[2]),
        3099.5,
        1e-9,
    );
}
