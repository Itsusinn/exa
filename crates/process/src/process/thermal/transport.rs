//! Hydraulic transport along reservoir-to-reservoir routes.
use super::*;

pub(super) fn plan<'a>(
    ds: &[Equipment],
    states: &[Option<State>],
    route: &'a Route,
    dt: f64,
) -> Result<Option<RoutedPacket<'a>>, String> {
    let mut head = 0.0;
    let mut resistance = 1e6;
    let mut pump = 0;
    for &(i, _, direction) in &route.inline {
        match ds[i].kind {
            EquipmentKind::Valve => {
                if ds[i].opening == 0.0 {
                    return Ok(None);
                }
                resistance += 1e6 / ds[i].opening.max(0.001).powi(2);
            }
            EquipmentKind::Pump => {
                if !ds[i].enabled {
                    return Ok(None);
                }
                let sign = direction * if ds[i].pump_reversed { -1 } else { 1 };
                if pump != 0 && pump != sign {
                    return Ok(None);
                }
                pump = sign;
                head += f64::from(sign) * PUMP_PRESSURE_PA;
                resistance += 1e6;
            }
            _ => resistance += 1e6,
        }
    }
    let drive = driving_pressure(ds, states, route, head)?;
    let q = (drive / resistance).clamp(-MAX_FLOW, MAX_FLOW);
    if q == 0.0 || (pump != 0 && q.signum() != f64::from(pump)) {
        return Ok(None);
    }
    let (from, to) = if q > 0.0 {
        (route.a, route.b)
    } else {
        (route.b, route.a)
    };
    let Some(s) = states[from].as_ref() else {
        return Ok(None);
    };
    let mut dv = q.abs() * dt;
    let (amounts, water, h) = if let Some(hydro) = &s.hydro {
        let liquid = hydro.liquid.as_ref();
        if pump != 0 && liquid.is_none() {
            return Ok(None);
        }
        let phase = liquid
            .or(hydro.vapor.as_ref())
            .ok_or("missing donor phase")?;
        let total: f64 = phase.amounts.iter().sum();
        dv = dv.min(total * phase.molar_volume_m3 * 0.01);
        let dn = dv / phase.molar_volume_m3;
        (
            phase.amounts.map(|n| n * dn / total),
            0.0,
            dn * phase.molar_enthalpy_j,
        )
    } else {
        let available = (s.volume - tank_area_m2(&ds[from]) * 0.5).max(0.0);
        let capacity = tank_capacity_m3(&ds[to]) - states[to].as_ref().map_or(0.0, |s| s.volume);
        dv = dv
            .min(available * 0.01)
            .min(capacity)
            .min(water_equilibrium_volume(drive, &ds[from], &ds[to]));
        let dn = dv * WATER_DENSITY_KG_M3 / WATER_MOLAR_MASS_KG;
        (
            [0.0; 2],
            dn,
            ds[from].internal_energy_j * dn / water_moles(&ds[from]),
        )
    };
    if dv <= 0.0 {
        return Ok(None);
    }
    Ok(Some(Packet {
        from,
        to,
        amounts,
        water,
        h,
        base_h: h,
        pressure: s.pressure,
        work: dv * head.abs(),
        rate: dv / dt * q.signum(),
        inline: &route.inline,
    }))
}

fn driving_pressure(
    ds: &[Equipment],
    states: &[Option<State>],
    route: &Route,
    head: f64,
) -> Result<f64, String> {
    let pressure = |i: usize| {
        states[i].as_ref().map_or(
            if ds[i].kind == EquipmentKind::Tank {
                ATM
            } else {
                0.0
            },
            |s| s.pressure,
        )
    };
    let known_density = |i: usize| -> Option<f64> {
        if ds[i].kind == EquipmentKind::Tank {
            return Some(WATER_DENSITY_KG_M3);
        }
        states[i]
            .as_ref()
            .and_then(|s| s.hydro.as_ref())
            .and_then(|s| s.liquid.as_ref().or(s.vapor.as_ref()))
            .map(|phase| {
                let mass: f64 = phase
                    .amounts
                    .iter()
                    .zip(thermo::MOLAR_MASS_KG)
                    .map(|(n, m)| n * m)
                    .sum();
                mass / (phase.amounts.iter().sum::<f64>() * phase.molar_volume_m3)
            })
    };
    // An empty sealed receiver has no density of its own; a prospective line
    // contains the other endpoint's fluid, rather than an invented water phase.
    let rho_a = known_density(route.a)
        .or_else(|| known_density(route.b))
        .unwrap_or(WATER_DENSITY_KG_M3);
    let rho_b = known_density(route.b)
        .or_else(|| known_density(route.a))
        .unwrap_or(WATER_DENSITY_KG_M3);
    let density = |i: usize| if i == route.a { rho_a } else { rho_b };
    // Zero-holdup lines use a lumped upwind density, not a distributed pipe
    // pressure field. Both nozzles are at y+0.5, so their elevation difference
    // is the origins' difference. A liquid vessel also loads its bottom port.
    let port_pressure = |i: usize| {
        pressure(i)
            + if ds[i].kind == EquipmentKind::Vessel {
                states[i].as_ref().map_or(0.0, |s| {
                    density(i) * G * (s.volume / tank_area_m2(&ds[i]) - 0.5).max(0.0)
                })
            } else {
                0.0
            }
    };
    let elevation = f64::from(ds[route.a].origin[1] - ds[route.b].origin[1]);
    let base = port_pressure(route.a) - port_pressure(route.b) + head;
    hydrostatic_drive(base, rho_a, rho_b, elevation)
}

// Apply packets in route order to the private candidate. Each transfer uses
// the potential energy immediately before and after moving its material.
pub(super) fn commit(
    ds: &mut [Equipment],
    packets: &[RoutedPacket<'_>],
    scale: f64,
) -> Result<(f64, Vec<f64>), String> {
    let mut rates = vec![0.0; ds.len()];
    let mut work = 0.0;
    for p in packets {
        let before_pe = potential(&ds[p.from]) + potential(&ds[p.to]);
        for (i, sign) in [(p.from, -1.0), (p.to, 1.0)] {
            if p.water > 0.0 {
                let n = water_moles(&ds[i]) + sign * p.water;
                if n < 0.0 {
                    return Err("depleted water".into());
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
                for (amount, moved) in n.iter_mut().zip(p.amounts) {
                    *amount += sign * moved;
                    if *amount < 0.0 {
                        return Err("depleted component".into());
                    }
                }
                ds[i].contents = thermo::materials_from_amounts(n);
            }
        }
        ds[p.from].internal_energy_j -= p.base_h;
        ds[p.to].internal_energy_j +=
            p.h + p.work + before_pe - potential(&ds[p.from]) - potential(&ds[p.to]);
        work += p.work;
        let signed = p.rate * scale;
        rates[p.from] -= signed.abs();
        rates[p.to] += signed.abs();
        for &(i, _, direction) in p.inline {
            rates[i] += signed * f64::from(direction);
        }
    }
    Ok((work, rates))
}
