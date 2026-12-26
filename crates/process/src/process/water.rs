//! Open-tank water circuits with sequential, bounded transfers.
use super::*;
use super::{hydraulics::Resistance, topology::Links};

#[derive(Clone, Debug)]
pub(super) struct Path {
    a: usize,
    b: usize,
    inline: Vec<(usize, i8)>,
}
pub(super) fn paths(devices: &[Equipment], links: &Links) -> Vec<Path> {
    let mut paths = Vec::new();
    for (a, tank) in devices
        .iter()
        .enumerate()
        .filter(|(_, d)| d.kind == EquipmentKind::Tank)
    {
        for start in 0..2 {
            let mut cursor = links[a][start];
            let mut seen = BTreeSet::new();
            let mut inline = Vec::new();
            while let Some((i, port)) = cursor {
                if !seen.insert(i) {
                    break;
                }
                if devices[i].kind == EquipmentKind::Tank {
                    if tank.id < devices[i].id {
                        paths.push(Path { a, b: i, inline });
                    }
                    break;
                }
                inline.push((i, if port == 0 { 1 } else { -1 }));
                cursor = links[i][1 - port];
            }
        }
    }
    paths
}

/// One bounded step; no input is mutated even if the result fails validation.
pub(super) fn solve(input: &[Equipment], dt_s: f64, paths: &[Path]) -> Result<FlowStep, String> {
    solver::validate_step(input.len(), dt_s)?;
    let mut devices = input.to_vec();
    for (i, d) in devices.iter().enumerate() {
        validate(d)?;
        if i > 0 && devices[i - 1].id == d.id {
            return Err("duplicate equipment identity".into());
        }
    }
    let initial_energy: f64 = devices.iter().map(stored_energy_j).sum();
    let initial_moles: f64 = devices.iter().map(water_moles).sum();
    let mut rates = vec![0.0; devices.len()];
    let mut connected = vec![false; devices.len()];
    let mut blocked = vec![false; devices.len()];
    let mut work = 0.0;
    for path in paths {
        connected[path.a] = true;
        connected[path.b] = true;
        let mut line = Resistance::new();
        for &(i, direction) in &path.inline {
            connected[i] = true;
            if !line.blocked && line.include(&devices[i], direction).is_err() {
                line.blocked = true;
            }
        }
        if line.blocked {
            for &(i, _) in &path.inline {
                blocked[i] = true;
            }
            continue;
        }
        let surface = |d: &Equipment| f64::from(d.origin[1]) + volume(d) / tank_area_m2(d);
        let drive =
            WATER_DENSITY_KG_M3 * G * (surface(&devices[path.a]) - surface(&devices[path.b]))
                + line.head;
        let Some(q) = line.flow(drive) else {
            continue;
        };
        let (from, to) = if q > 0.0 {
            (path.a, path.b)
        } else {
            (path.b, path.a)
        };
        // A liquid nozzle at 0.5 m cannot draw the heel beneath it.
        let available = (volume(&devices[from]) - tank_area_m2(&devices[from]) * 0.5).max(0.0);
        let capacity = (tank_capacity_m3(&devices[to]) - volume(&devices[to])).max(0.0);
        // Do not cross the hydrostatic equilibrium in a finite explicit step.
        let equilibrium = water_equilibrium_volume(drive, &devices[from], &devices[to]);
        let dv = (q.abs() * dt_s)
            .min(available)
            .min(capacity)
            .min(equilibrium);
        if dv <= 0.0 {
            continue;
        }
        let dn = dv * WATER_DENSITY_KG_M3 / WATER_MOLAR_MASS_KG;
        let old_pe = potential(&devices[from]) + potential(&devices[to]);
        let transferred_u = devices[from].internal_energy_j * (dn / water_moles(&devices[from]));
        let from_n = water_moles(&devices[from]) - dn;
        let to_n = water_moles(&devices[to]) + dn;
        devices[from].contents = vec![MaterialAmount {
            material: WATER_MATERIAL.into(),
            moles: from_n,
        }];
        devices[to].contents = vec![MaterialAmount {
            material: WATER_MATERIAL.into(),
            moles: to_n,
        }];
        let pump_work = dv * line.head.abs();
        let dissipated = old_pe - potential(&devices[from]) - potential(&devices[to]) + pump_work;
        devices[from].internal_energy_j -= transferred_u;
        devices[to].internal_energy_j += transferred_u + dissipated;
        work += pump_work;
        let signed_rate = dv / dt_s * q.signum();
        rates[path.a] -= signed_rate;
        rates[path.b] += signed_rate;
        for &(i, direction) in &path.inline {
            rates[i] += signed_rate * f64::from(direction);
        }
    }
    for (i, d) in devices.iter_mut().enumerate() {
        validate(d)?;
        let status = if !connected[i] {
            OperatingState::Disconnected
        } else if blocked[i] {
            OperatingState::Closed
        } else {
            OperatingState::from_flow(rates[i])
        };
        d.reading = Some(water_reading(d, rates[i], status.status()));
    }
    let final_energy: f64 = devices.iter().map(stored_energy_j).sum();
    let final_moles: f64 = devices.iter().map(water_moles).sum();
    if (final_energy - initial_energy - work).abs() > 1e-6 * initial_energy.abs().max(1.0)
        || (final_moles - initial_moles).abs() > 1e-10 * initial_moles.max(1.0)
    {
        return Err("process conservation check failed".into());
    }
    Ok(FlowStep {
        devices,
        pump_work_j: work,
    })
}
