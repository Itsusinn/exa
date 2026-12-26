//! Bounded industrial steps over immutable facts. Topology and dispatch are
//! shared across water, thermal and unit circuits. Inline devices have zero holdup.
use crate::thermo;
use exa_model::geometry::{
    ports, process_capacity_m3, process_centroid_height_m, tank_area_m2, tank_capacity_m3,
};
use exa_model::{Equipment, EquipmentKind, EquipmentReading, MaterialAmount, OperatingState};
use std::collections::{BTreeMap, BTreeSet};
mod hydraulics;
mod pump_power;
mod solver;
mod thermal;
mod topology;
mod units;
mod water;
mod water_exchange;
pub use pump_power::{pump_demands, pump_hydraulic_power_w};
pub use solver::solve;
pub use thermal::{charge, heat};
pub use topology::{topology, Group};
pub use water_exchange::{fill_water_up_to, withdraw_water_exact, WaterExchange};

pub const WATER_MATERIAL: &str = "icheme:water";
pub const WATER_DENSITY_KG_M3: f64 = 1000.0;
pub const WATER_MOLAR_MASS_KG: f64 = 0.01801528;
pub const WATER_HEAT_CAPACITY_J_KG_K: f64 = 4180.0;
/// Legacy 2 m by 3 m fixture dimensions; production calculations use each instance.
pub const TANK_AREA_M2: f64 = std::f64::consts::PI * 0.9 * 0.9;
pub const TANK_CAPACITY_M3: f64 = TANK_AREA_M2 * 2.8;
pub const PUMP_PRESSURE_PA: f64 = 50_000.0;
const G: f64 = 9.80665;
const ATM: f64 = 101_325.0;
const MAX_FLOW: f64 = 0.02;

// Both free surfaces move when volume is transferred. Retain the original
// expression for equal areas, including the legacy default geometry.
fn water_equilibrium_volume(drive: f64, from: &Equipment, to: &Equipment) -> f64 {
    let a = tank_area_m2(from);
    let b = tank_area_m2(to);
    if a == b {
        drive.abs() * a / (2.0 * WATER_DENSITY_KG_M3 * G)
    } else {
        drive.abs() / (WATER_DENSITY_KG_M3 * G * (1.0 / a + 1.0 / b))
    }
}

pub struct FlowStep {
    pub devices: Vec<Equipment>,
    pub pump_work_j: f64,
}
pub fn water_moles(device: &Equipment) -> f64 {
    device
        .contents
        .iter()
        .filter(|c| c.material == WATER_MATERIAL)
        .map(|c| c.moles)
        .sum()
}
fn volume(device: &Equipment) -> f64 {
    water_moles(device) * WATER_MOLAR_MASS_KG / WATER_DENSITY_KG_M3
}
fn potential(device: &Equipment) -> f64 {
    if device.kind.is_planning() {
        return 0.0;
    }
    if matches!(device.kind, EquipmentKind::Vessel | EquipmentKind::Reboiler) {
        // Lumped sealed-vessel model: fixed geometric centre of mass. The legacy
        // open-water model retains its level-dependent gravitational energy.
        let mass: f64 = device
            .contents
            .iter()
            .map(|c| {
                thermo::MATERIAL_IDS
                    .iter()
                    .position(|id| *id == c.material)
                    .map_or(0.0, |i| c.moles * thermo::MOLAR_MASS_KG[i])
            })
            .sum();
        return mass * G * (f64::from(device.origin[1]) + process_centroid_height_m(device));
    }
    let v = volume(device);
    WATER_DENSITY_KG_M3 * v * G * (f64::from(device.origin[1]) + v / (2.0 * tank_area_m2(device)))
}
pub fn stored_energy_j(device: &Equipment) -> f64 {
    device.internal_energy_j + potential(device)
}
fn validate(device: &Equipment) -> Result<(), String> {
    if !device.valid() {
        return Err("invalid equipment facts".into());
    }
    if device.contents.iter().any(|c| c.material != WATER_MATERIAL) {
        return Err("unsupported material: test loop accepts liquid water only".into());
    }
    if device.kind != EquipmentKind::Tank
        && (!device.contents.is_empty() || device.internal_energy_j != 0.0)
    {
        return Err("inline inventory unsupported; existing contents preserved".into());
    }
    if volume(device) > tank_capacity_m3(device) + 1e-10 || device.internal_energy_j < 0.0 {
        return Err("water capacity or energy outside model".into());
    }
    let mass = water_moles(device) * WATER_MOLAR_MASS_KG;
    if (mass == 0.0 && device.internal_energy_j != 0.0)
        || (mass > 0.0 && device.internal_energy_j / (mass * WATER_HEAT_CAPACITY_J_KG_K) > 100.0)
    {
        return Err("temperature outside single-liquid test range 273.15–373.15 K".into());
    }
    Ok(())
}
pub fn fill_water(device: &mut Equipment, liters: f64, temp_k: f64) -> Result<(f64, f64), String> {
    validate(device)?;
    if device.kind != EquipmentKind::Tank
        || !liters.is_finite()
        || liters <= 0.0
        || !temp_k.is_finite()
        || !(273.15..=373.15).contains(&temp_k)
        // Match validation's volume tolerance: L -> m3 roundoff must not reject
        // an exactly full parameterized tank. Never discard the supplied mass.
        || volume(device) + liters / 1000.0 > tank_capacity_m3(device) + 1e-10
    {
        return Err("invalid water amount, temperature or tank capacity".into());
    }
    let before = stored_energy_j(device);
    let moles = liters / WATER_MOLAR_MASS_KG;
    let total = water_moles(device) + moles;
    device.contents = vec![MaterialAmount {
        material: WATER_MATERIAL.into(),
        moles: total,
    }];
    device.internal_energy_j += liters * WATER_HEAT_CAPACITY_J_KG_K * (temp_k - 273.15);
    device.reading = None;
    Ok((moles, stored_energy_j(device) - before))
}
pub fn drain_water(device: &mut Equipment) -> Result<(f64, f64), String> {
    validate(device)?;
    if device.kind != EquipmentKind::Tank {
        return Err("only a tank can be drained".into());
    }
    let result = (water_moles(device), stored_energy_j(device));
    device.contents.clear();
    device.internal_energy_j = 0.0;
    device.reading = None;
    Ok(result)
}

fn water_reading(d: &Equipment, flow_m3_s: f64, status: String) -> EquipmentReading {
    let mass = water_moles(d) * WATER_MOLAR_MASS_KG;
    EquipmentReading {
        temperature_k: (mass > 0.0)
            .then(|| 273.15 + d.internal_energy_j / (mass * WATER_HEAT_CAPACITY_J_KG_K)),
        pressure_pa: (d.kind == EquipmentKind::Tank)
            .then(|| ATM + WATER_DENSITY_KG_M3 * G * (volume(d) / tank_area_m2(d) - 0.5).max(0.0)),
        volume_m3: volume(d),
        capacity_m3: if d.kind == EquipmentKind::Tank {
            tank_capacity_m3(d)
        } else {
            0.0
        },
        flow_m3_s,
        status,
        thermal: None,
    }
}

/// Refresh an open tank after external exchange. Its net inflow covers the
/// entire step, including pipes. The status still describes the pipe circuit.
pub fn water_tank_reading(
    tank: &Equipment,
    initial_moles: f64,
    dt_s: f64,
    pipe_status: &str,
) -> Result<EquipmentReading, String> {
    validate(tank)?;
    if tank.kind != EquipmentKind::Tank
        || !initial_moles.is_finite()
        || initial_moles < 0.0
        || !dt_s.is_finite()
        || dt_s <= 0.0
    {
        return Err("invalid water tank observation".into());
    }
    let net =
        (water_moles(tank) - initial_moles) * WATER_MOLAR_MASS_KG / WATER_DENSITY_KG_M3 / dt_s;
    let reading = water_reading(tank, net, pipe_status.into());
    if !reading.valid() {
        return Err("invalid water tank reading".into());
    }
    Ok(reading)
}

#[derive(Clone)]
struct State {
    temperature: f64,
    pressure: f64,
    volume: f64,
    hydro: Option<thermo::ThermoState>,
}
fn state(d: &Equipment) -> Result<Option<State>, String> {
    match d.kind {
        EquipmentKind::Tank => {
            validate(d)?;
            let v = volume(d);
            Ok((v > 0.0).then(|| State {
                temperature: 273.15
                    + d.internal_energy_j
                        / (water_moles(d) * WATER_MOLAR_MASS_KG * WATER_HEAT_CAPACITY_J_KG_K),
                pressure: ATM + WATER_DENSITY_KG_M3 * G * (v / tank_area_m2(d) - 0.5).max(0.0),
                volume: v,
                hydro: None,
            }))
        }
        EquipmentKind::Vessel | EquipmentKind::Reboiler => {
            if d.is_empty() {
                if d.internal_energy_j != 0.0 {
                    return Err("empty vessel has energy".into());
                }
                return Ok(None);
            }
            let s = thermo::uv(
                d.internal_energy_j,
                process_capacity_m3(d),
                thermo::amounts_from_materials(&d.contents)?,
            )?;
            let liquid_volume = s.liquid.as_ref().map_or(0.0, |phase| {
                phase.amounts.iter().sum::<f64>() * phase.molar_volume_m3
            });
            Ok(Some(State {
                temperature: s.temperature_k,
                pressure: s.pressure_pa,
                volume: liquid_volume,
                hydro: Some(s),
            }))
        }
        _ => {
            if !d.is_empty() || d.internal_energy_j != 0.0 {
                return Err("inline inventory unsupported".into());
            }
            Ok(None)
        }
    }
}
#[derive(Clone)]
struct Packet<P> {
    from: usize,
    to: usize,
    amounts: [f64; 2],
    water: f64,
    h: f64,
    base_h: f64,
    pressure: f64,
    work: f64,
    rate: f64,
    // Thermal paths are borrowed. Unit passages can be reversed for this step.
    inline: P,
}
/// A zero-holdup line has no density profile to resolve a density inversion.
/// Accept only a unique consistent donor, otherwise hold the group. Swapping
/// endpoint identities must change only the sign of the result.
fn hydrostatic_drive(base: f64, rho_a: f64, rho_b: f64, elevation: f64) -> Result<f64, String> {
    let a = base + rho_a * G * elevation;
    let b = base + rho_b * G * elevation;
    let tolerance = 1e-10
        * base
            .abs()
            .max((rho_a * G * elevation).abs())
            .max((rho_b * G * elevation).abs())
            .max(1.0);
    if !a.is_finite() || !b.is_finite() {
        return Err("non-finite hydraulic head".into());
    }
    if a.abs() <= tolerance || b.abs() <= tolerance {
        return Ok(0.0);
    }
    if a.signum() != b.signum() {
        return Err("unequal-density elevation needs a resolved line pressure profile".into());
    }
    Ok(if a > 0.0 { a } else { b })
}
struct Depletion {
    water: &'static str,
    component: &'static str,
}

impl<P> Packet<P> {
    // Apply to a private candidate in route order. Discard the entire trial
    // on error, including any earlier changes to the source inventory.
    fn apply(&self, ds: &mut [Equipment], depleted: Depletion) -> Result<(), String> {
        let before_pe = potential(&ds[self.from]) + potential(&ds[self.to]);
        for (i, sign) in [(self.from, -1.0), (self.to, 1.0)] {
            if self.water > 0.0 {
                let n = water_moles(&ds[i]) + sign * self.water;
                if n < 0.0 {
                    return Err(depleted.water.into());
                }
                ds[i].contents = if n == 0.0 {
                    vec![]
                } else {
                    vec![MaterialAmount {
                        material: WATER_MATERIAL.into(),
                        moles: n,
                    }]
                };
            } else {
                let mut n = thermo::amounts_from_materials(&ds[i].contents)?;
                for (amount, moved) in n.iter_mut().zip(self.amounts) {
                    *amount += sign * moved;
                    if *amount < 0.0 {
                        return Err(depleted.component.into());
                    }
                }
                ds[i].contents = thermo::materials_from_amounts(n);
            }
        }
        ds[self.from].internal_energy_j -= self.base_h;
        ds[self.to].internal_energy_j +=
            self.h + self.work + before_pe - potential(&ds[self.from]) - potential(&ds[self.to]);
        Ok(())
    }

    fn temperature_at(&self, h: f64) -> Result<f64, String> {
        if self.water > 0.0 {
            Ok(273.15 + h / (self.water * WATER_MOLAR_MASS_KG * WATER_HEAT_CAPACITY_J_KG_K))
        } else {
            Ok(thermo::ph(self.pressure, h, self.amounts)?.temperature_k)
        }
    }
    fn enthalpy_at(&self, t: f64) -> Result<f64, String> {
        if self.water > 0.0 {
            if !(273.15..=373.15).contains(&t) {
                return Err("water heat limit".into());
            }
            Ok(self.water * WATER_MOLAR_MASS_KG * WATER_HEAT_CAPACITY_J_KG_K * (t - 273.15))
        } else {
            Ok(thermo::tp(t, self.pressure, self.amounts)?.enthalpy_j)
        }
    }
}
#[cfg(test)]
mod tests {
    use super::*;
    use exa_model::MAX_EQUIPMENT;
    fn device(id: u64, kind: EquipmentKind, x: i32) -> Equipment {
        Equipment {
            revision: 7,
            thermal: None,
            ..Equipment::empty(id, kind, [x, 10, 0])
        }
    }
    fn circuit(pumped: bool) -> Vec<Equipment> {
        let mut result = vec![
            device(1, EquipmentKind::Tank, 0),
            device(
                2,
                if pumped {
                    EquipmentKind::Pump
                } else {
                    EquipmentKind::Pipe
                },
                2,
            ),
            device(3, EquipmentKind::Valve, 3),
            device(4, EquipmentKind::Tank, 4),
        ];
        fill_water(&mut result[0], 3000.0, 293.15).unwrap();
        fill_water(&mut result[3], 4000.0, 303.15).unwrap();
        result[1].enabled = true;
        result
    }
    fn energy(ds: &[Equipment]) -> f64 {
        ds.iter().map(stored_energy_j).sum()
    }
    fn amount(ds: &[Equipment]) -> f64 {
        ds.iter().map(water_moles).sum()
    }
    fn solve_water(ds: &[Equipment], dt: f64) -> Result<FlowStep, String> {
        water::solve(ds, dt, &water::paths(ds, &topology::links(ds)?))
    }

    #[test]
    fn opposed_pumps_close_the_whole_water_path_and_recover_without_retracing() {
        let mut ds = circuit(true);
        ds[3].origin[0] = 5;
        ds[3].id = 5;
        ds.insert(3, device(4, EquipmentKind::Pump, 4));
        ds[3].enabled = true;
        ds[3].pump_reversed = true;
        let group = topology(&ds).unwrap().pop().unwrap();
        for opening in [0.0, 1.0] {
            ds[2].opening = opening;
            let closed = group.solve(&ds, 0.2).unwrap();
            assert_eq!(closed.pump_work_j, 0.0);
            for (i, d) in closed.devices.iter().enumerate() {
                assert_eq!(d.contents, ds[i].contents);
                let reading = d.reading.as_ref().unwrap();
                assert_eq!(reading.flow_m3_s, 0.0);
                assert_eq!(
                    reading.status,
                    if (1..=3).contains(&i) {
                        "closed"
                    } else {
                        "idle"
                    }
                );
            }
        }
        ds[3].pump_reversed = false;
        let flowing = group.solve(&ds, 0.2).unwrap();
        assert!(flowing.pump_work_j > 0.0);
        assert!(water_moles(&flowing.devices[0]) < water_moles(&ds[0]));
    }

    #[test]
    fn external_tank_reading_uses_current_facts_and_net_flow_over_the_whole_step() {
        let mut tank = device(1, EquipmentKind::Tank, 0);
        tank.tank_size = Some(exa_model::TankSize {
            diameter: 4,
            height: 8,
        });
        fill_water_up_to(&mut tank, 9000.0, 310.0).unwrap();
        let start = water_moles(&tank);
        fill_water_up_to(&mut tank, 10.0, 293.15).unwrap();
        withdraw_water_exact(&mut tank, 0.5).unwrap();
        let r = water_tank_reading(&tank, start, 0.2, "flowing").unwrap();
        let solved = solve_water(std::slice::from_ref(&tank), 0.2).unwrap();
        let mut expected = solved.devices[0].reading.clone().unwrap();
        assert!((r.flow_m3_s - 0.0475).abs() < 1e-12);
        assert_eq!(r.status, "flowing");
        assert!(r.pressure_pa.unwrap() > ATM);
        expected.flow_m3_s = r.flow_m3_s;
        expected.status.clone_from(&r.status);
        assert_eq!(r, expected);
        assert!(water_tank_reading(&tank, start, 0.0, "").is_err());
        assert!(water_tank_reading(&tank, f64::NAN, 0.2, "").is_err());
        assert!(water_tank_reading(&tank, start, 0.2, &"x".repeat(97)).is_err());
    }

    #[test]
    fn group_links_are_local_and_cached_paths_observe_live_controls() {
        let mut a = circuit(true);
        let mut b = a.clone();
        for (i, d) in a.iter_mut().enumerate() {
            d.id = 1 + 2 * i as u64;
        }
        for (i, d) in b.iter_mut().enumerate() {
            d.id = 2 + 2 * i as u64;
            d.origin[2] += 20;
        }
        let mut all: BTreeMap<_, _> = a.iter().chain(&b).map(|d| (d.id, d.clone())).collect();
        let sorted: Vec<_> = all.values().cloned().collect();
        let groups = topology(&sorted).unwrap();
        assert_eq!(groups.len(), 2);
        assert_eq!(groups[0].ids(), [1, 3, 5, 7]);
        assert_eq!(groups[1].ids(), [2, 4, 6, 8]);
        let forward = groups[0].solve(&a, 0.2).unwrap();
        assert!(water_moles(&forward.devices[0]) < water_moles(&a[0]));
        a[1].pump_reversed = true;
        all.insert(a[1].id, a[1].clone());
        assert!(groups[0].matches_map(&all));
        let reversed = groups[0].solve(&a, 0.2).unwrap();
        assert!(water_moles(&reversed.devices[0]) > water_moles(&a[0]));
        assert_eq!(reversed.devices, solve(&a, 0.2).unwrap().devices);
        a[2].opening = 0.0;
        assert_eq!(
            water_moles(&groups[0].solve(&a, 0.2).unwrap().devices[0]),
            water_moles(&a[0])
        );
        a[2].axis = 1;
        all.insert(a[2].id, a[2].clone());
        assert!(!groups[0].matches_map(&all));
        assert!(groups[1].matches_map(&all));
        assert!(groups[0].solve(&a, 0.2).is_err());
        assert!(groups[0].solve(&b, 0.2).is_err());
        assert!(groups[1].solve(&b, f64::NAN).is_err());
        assert!(groups[1].solve(&b[..3], 0.2).is_err());
    }

    #[test]
    fn cached_route_errors_yield_to_live_state_and_expire_with_geometry() {
        let mut batch = [
            device(1, EquipmentKind::Tank, 0),
            device(2, EquipmentKind::Vessel, 2),
        ];
        fill_water(&mut batch[0], 3000.0, 300.0).unwrap();
        let group = topology(&batch).unwrap().pop().unwrap();
        let paused = group.solve(&batch, 0.2).unwrap();
        let expected = OperatingState::Paused(
            "legacy water and sealed hydrocarbons cannot share a fluid circuit",
        )
        .status();
        assert!(paused
            .devices
            .iter()
            .all(|d| d.reading.as_ref().unwrap().status == expected));
        assert_eq!(paused.pump_work_j, 0.0);
        assert_eq!(paused.devices[0].contents, batch[0].contents);

        batch[1].internal_energy_j = 1.0;
        let invalid = group.solve(&batch, 0.2).unwrap();
        assert_eq!(
            invalid.devices[1].reading.as_ref().unwrap().status,
            OperatingState::Paused("empty vessel has energy").status()
        );
        batch[1].internal_energy_j = 0.0;
        assert_eq!(group.solve(&batch, 0.2).unwrap().devices, paused.devices);

        // Same IDs and port positions, but a different reservoir model.
        batch[1].kind = EquipmentKind::Tank;
        let current = batch.iter().cloned().map(|d| (d.id, d)).collect();
        assert!(!group.matches_map(&current));
        assert!(group.solve(&batch, 0.2).is_err());
        let fresh = topology(&batch).unwrap().pop().unwrap();
        assert_ne!(fresh, group);
        assert!(water_moles(&fresh.solve(&batch, 0.2).unwrap().devices[1]) > 0.0);
    }

    #[test]
    fn differently_sized_water_tanks_follow_levels_and_conserve_energy() {
        let mut ds = vec![
            device(1, EquipmentKind::Tank, 0),
            device(2, EquipmentKind::Pipe, 4),
            device(3, EquipmentKind::Tank, 5),
        ];
        ds[0].tank_size = Some(exa_model::TankSize {
            diameter: 4,
            height: 8,
        });
        // D4 nozzles use local z=1.5; align them with the narrow line at z=0.5.
        ds[0].origin[2] = -1;
        assert!(exa_model::geometry::connected(
            ports(&ds[0])[1],
            ports(&ds[1])[0]
        ));
        assert!(exa_model::geometry::connected(
            ports(&ds[1])[1],
            ports(&ds[2])[0]
        ));
        let a = tank_area_m2(&ds[0]);
        let b = tank_area_m2(&ds[2]);
        fill_water(&mut ds[0], a * 1500.0, 300.0).unwrap();
        fill_water(&mut ds[2], b * 1500.0, 300.0).unwrap();
        let balanced = solve(&ds, 0.2).unwrap();
        assert!((water_moles(&balanced.devices[0]) - water_moles(&ds[0])).abs() < 1e-8);
        // A much larger amount in the wide tank is not a pressure difference.
        assert!(water_moles(&ds[0]) > water_moles(&ds[2]) * 4.0);
        fill_water(&mut ds[0], 1000.0, 300.0).unwrap();
        let initial_n = amount(&ds);
        let initial_e = energy(&ds);
        let source_n = water_moles(&ds[0]);
        for _ in 0..200 {
            ds = solve(&ds, 0.2).unwrap().devices;
            assert!(volume(&ds[0]) / a >= volume(&ds[2]) / b - 1e-12);
        }
        assert!(water_moles(&ds[0]) < source_n);
        assert!((amount(&ds) - initial_n).abs() < initial_n * 1e-12);
        assert!((energy(&ds) - initial_e).abs() < initial_e * 1e-12);
        assert_eq!(
            ds[0].reading.as_ref().unwrap().capacity_m3,
            tank_capacity_m3(&ds[0])
        );
        let mut full = device(4, EquipmentKind::Tank, 10);
        full.tank_size = ds[0].tank_size;
        let liters = tank_capacity_m3(&full) * 1000.0;
        fill_water(&mut full, liters, 300.0).unwrap();
        let before = full.clone();
        assert!(fill_water(&mut full, 1.0, 300.0).is_err());
        assert_eq!(full, before);
    }

    #[test]
    fn explicit_default_tanks_keep_legacy_water_results() {
        let ds = circuit(true);
        let mut explicit = ds.clone();
        for d in &mut explicit {
            if d.kind == EquipmentKind::Tank {
                d.tank_size = Some(exa_model::TankSize {
                    diameter: 2,
                    height: 3,
                });
            }
        }
        let legacy = solve(&ds, 0.2).unwrap();
        let mut sized = solve(&explicit, 0.2).unwrap();
        for d in &mut sized.devices {
            d.tank_size = None;
        }
        assert_eq!(legacy.devices, sized.devices);
        assert_eq!(legacy.pump_work_j, sized.pump_work_j);
    }
    #[test]
    fn pumped_reverse_gradient_conserves_mass_and_total_energy() {
        let initial = circuit(true);
        let mut ds = initial.clone();
        let mut work = 0.0;
        for _ in 0..500 {
            let step = solve(&ds, 0.2).unwrap();
            work += step.pump_work_j;
            ds = step.devices;
        }
        assert!(water_moles(&ds[0]) < water_moles(&initial[0]));
        assert!(work > 0.0);
        assert!((amount(&ds) - amount(&initial)).abs() < 1e-6);
        assert!((energy(&ds) - energy(&initial) - work).abs() < 1e-4);
        assert!(ds.iter().all(|d| d.revision == 7));
        assert!(ds[1].reading.as_ref().unwrap().pressure_pa.is_none());
    }
    #[test]
    fn natural_flow_reverses_and_controls_stop_the_entire_series() {
        let ds = circuit(false);
        let next = solve(&ds, 0.2).unwrap();
        assert!(water_moles(&next.devices[0]) > water_moles(&ds[0]));
        assert_eq!(next.pump_work_j, 0.0);
        assert!((energy(&next.devices) - energy(&ds)).abs() < 1e-6);
        let mut pumped = circuit(true);
        pumped[1].enabled = false;
        let off = solve(&pumped, 0.2).unwrap();
        assert_eq!(water_moles(&off.devices[0]), water_moles(&pumped[0]));
        pumped[1].enabled = true;
        pumped[2].opening = 0.0;
        let closed = solve(&pumped, 0.2).unwrap();
        assert_eq!(water_moles(&closed.devices[0]), water_moles(&pumped[0]));
        pumped[2].opening = 1.0;
        pumped[1].pump_reversed = true;
        assert!(water_moles(&solve(&pumped, 0.2).unwrap().devices[0]) > water_moles(&pumped[0]));
        let full = solve(&pumped, 0.2).unwrap().devices[1]
            .reading
            .as_ref()
            .unwrap()
            .flow_m3_s
            .abs();
        pumped[2].opening = 0.1;
        assert!(
            solve(&pumped, 0.2).unwrap().devices[1]
                .reading
                .as_ref()
                .unwrap()
                .flow_m3_s
                .abs()
                < full
        );
    }
    #[test]
    fn disconnects_capacity_and_nozzle_heel_do_not_destroy_water() {
        let mut ds = circuit(true);
        ds.remove(2);
        assert_eq!(
            water_moles(&solve(&ds, 0.2).unwrap().devices[0]),
            water_moles(&ds[0])
        );
        ds = circuit(true);
        drain_water(&mut ds[3]).unwrap();
        fill_water(&mut ds[3], TANK_CAPACITY_M3 * 1000.0, 293.15).unwrap();
        assert_eq!(
            water_moles(&solve(&ds, 0.2).unwrap().devices[0]),
            water_moles(&ds[0])
        );
        drain_water(&mut ds[0]).unwrap();
        fill_water(&mut ds[0], 100.0, 293.15).unwrap();
        drain_water(&mut ds[3]).unwrap();
        assert_eq!(
            water_moles(&solve(&ds, 0.2).unwrap().devices[0]),
            water_moles(&ds[0])
        );
    }
    #[test]
    fn unsupported_inventory_and_heating_fail_without_mutating_input() {
        let mut ds = circuit(true);
        ds[0].contents[0].material = "game:oil".into();
        let before = ds.clone();
        assert!(solve_water(&ds, 0.2).is_err());
        assert_eq!(ds, before);
        ds = circuit(true);
        ds[1].contents = ds[0].contents.clone();
        assert!(solve_water(&ds, 0.2).is_err());
        ds = circuit(true);
        drain_water(&mut ds[0]).unwrap();
        drain_water(&mut ds[3]).unwrap();
        fill_water(&mut ds[0], 3000.0, 373.15).unwrap();
        fill_water(&mut ds[3], 4000.0, 373.15).unwrap();
        let before = ds.clone();
        assert!(solve_water(&ds, 0.2).is_err());
        assert_eq!(ds, before);
        assert!(solve(&[], f64::NAN).is_err());
        assert!(solve(&[], 1.0).is_err());
    }
    #[test]
    fn test_source_and_sink_account_for_gravitational_energy() {
        let mut tank = device(1, EquipmentKind::Tank, 0);
        let (added_n, added_e) = fill_water(&mut tank, 1000.0, 293.15).unwrap();
        assert_eq!(added_n, water_moles(&tank));
        assert_eq!(added_e, stored_energy_j(&tank));
        assert!(added_e > tank.internal_energy_j);
        let before = tank.clone();
        assert!(fill_water(&mut tank, 1e20, 293.15).is_err());
        assert_eq!(tank, before);
        let removed = drain_water(&mut tank).unwrap();
        assert_eq!(removed, (added_n, added_e));
        assert!(tank.is_empty());
        assert_eq!(stored_energy_j(&tank), 0.0);
    }
    #[test]
    fn maximum_size_graph_is_bounded_and_order_independent() {
        let started = std::time::Instant::now();
        let mut ds = vec![device(1, EquipmentKind::Tank, 0)];
        ds.extend(
            (1..MAX_EQUIPMENT - 1).map(|i| device(i as u64 + 1, EquipmentKind::Pipe, i as i32 + 1)),
        );
        ds.push(device(
            MAX_EQUIPMENT as u64,
            EquipmentKind::Tank,
            MAX_EQUIPMENT as i32,
        ));
        fill_water(&mut ds[0], 3000.0, 293.15).unwrap();
        fill_water(&mut ds[MAX_EQUIPMENT - 1], 1000.0, 293.15).unwrap();
        let a = solve(&ds, 0.2).unwrap();
        assert!(water_moles(&a.devices[0]) < water_moles(&ds[0]));
        ds.reverse();
        let b = solve(&ds, 0.2).unwrap();
        assert_eq!(a.devices, b.devices);
        assert_eq!(a.devices.len(), MAX_EQUIPMENT);
        ds.push(device(9999, EquipmentKind::Pipe, 2000));
        assert!(solve(&ds, 0.2).is_err());
        eprintln!("two 1024-device process steps: {:?}", started.elapsed());
    }

    #[test]
    fn bent_water_line_descends_across_height_without_creating_mass_or_energy() {
        let mut ds = vec![
            device(1, EquipmentKind::Tank, 0),
            device(2, EquipmentKind::Pipe, 2),
            device(3, EquipmentKind::Pipe, 2),
            device(4, EquipmentKind::Pipe, 2),
            device(5, EquipmentKind::Pipe, 3),
            device(6, EquipmentKind::Pipe, 4),
            device(7, EquipmentKind::Tank, 5),
        ];
        ds[0].origin[1] = 12;
        ds[1].origin[1] = 12;
        ds[1].pipe_ends = Some([0, 2]);
        ds[2].origin[1] = 11;
        ds[2].axis = 1;
        ds[2].pipe_ends = Some([2, 3]);
        ds[3].pipe_ends = Some([1, 3]);
        fill_water(&mut ds[0], 4000.0, 300.0).unwrap();
        fill_water(&mut ds[6], 4000.0, 300.0).unwrap();
        let n: f64 = ds.iter().map(water_moles).sum();
        let e: f64 = ds.iter().map(stored_energy_j).sum();
        let donor = water_moles(&ds[0]);
        for _ in 0..20 {
            ds = solve(&ds, 0.2).unwrap().devices;
        }
        assert!(water_moles(&ds[0]) < donor);
        assert!((ds.iter().map(water_moles).sum::<f64>() - n).abs() < n * 1e-12);
        assert!((ds.iter().map(stored_energy_j).sum::<f64>() - e).abs() < e * 1e-10);
    }
}
