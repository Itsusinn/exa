//! Coupled, bounded lumped-vessel transport. Hydraulic circuits exchange heat but never material.
use super::*;
use super::{solver::audit, topology::Links};

mod exchange;
mod readings;
mod transport;

#[cfg(test)]
mod tests;

pub fn charge(device: &mut Equipment, amounts: [f64; 2], temperature: f64) -> Result<f64, String> {
    if !device.valid()
        || !matches!(device.kind, EquipmentKind::Vessel | EquipmentKind::Reboiler)
        || !device.is_empty()
        || device.internal_energy_j != 0.0
    {
        return Err("charge requires an empty sealed vessel".into());
    }
    let state = thermo::tv(temperature, process_capacity_m3(device), amounts)?;
    let mut next = device.clone();
    next.contents = thermo::materials_from_amounts(amounts);
    next.internal_energy_j = state.internal_energy_j;
    next.reading = None;
    if !next.valid() {
        return Err("invalid charged vessel".into());
    }
    let energy = stored_energy_j(&next);
    *device = next;
    Ok(energy)
}

pub fn heat(device: &mut Equipment, joules: f64) -> Result<(), String> {
    if !device.valid()
        || !matches!(device.kind, EquipmentKind::Vessel | EquipmentKind::Reboiler)
        || device.is_empty()
        || !joules.is_finite()
        || joules.abs() > 1e15
    {
        return Err("heat requires a charged sealed vessel and finite energy".into());
    }
    let u = device.internal_energy_j + joules;
    thermo::uv(
        u,
        process_capacity_m3(device),
        thermo::amounts_from_materials(&device.contents)?,
    )?;
    device.internal_energy_j = u;
    device.reading = None;
    Ok(())
}

fn reservoir(d: &Equipment) -> bool {
    matches!(d.kind, EquipmentKind::Tank | EquipmentKind::Vessel)
}

#[derive(Clone, Debug)]
pub(super) struct Route {
    a: usize,
    b: usize,
    inline: Vec<(usize, usize, i8)>,
}

pub(super) fn routes(ds: &[Equipment], ls: &Links) -> Result<Vec<Route>, String> {
    let mut result = vec![];
    for (a, d) in ds.iter().enumerate().filter(|(_, d)| reservoir(d)) {
        for start in 0..2 {
            let mut cursor = ls[a][start];
            let mut seen = BTreeSet::new();
            let mut inline = vec![];
            while let Some((i, port)) = cursor {
                if !seen.insert((i, port / 2)) {
                    break;
                }
                if reservoir(&ds[i]) {
                    if d.kind != ds[i].kind {
                        return Err(
                            "legacy water and sealed hydrocarbons cannot share a fluid circuit"
                                .into(),
                        );
                    }
                    if d.id < ds[i].id {
                        result.push(Route { a, b: i, inline });
                    }
                    break;
                }
                inline.push((i, port / 2, if port % 2 == 0 { 1 } else { -1 }));
                cursor = ls[i][port ^ 1];
            }
        }
    }
    // A packet has one accepted inlet per slice. Serial exchangers would need a
    // coupled dependency solve; equipment identity must never pick their order.
    if result.iter().any(|route| {
        route
            .inline
            .iter()
            .filter(|(i, _, _)| ds[*i].kind == EquipmentKind::HeatExchanger)
            .count()
            > 1
    }) {
        return Err("multiple exchangers on one fluid route are unsupported".into());
    }
    Ok(result)
}

type RoutedPacket<'a> = Packet<&'a [(usize, usize, i8)]>;

pub(super) fn solve_coupled(
    input: &[Equipment],
    dt: f64,
    paths: &Result<Vec<Route>, String>,
) -> Result<FlowStep, String> {
    let states: Vec<_> = input.iter().map(state).collect::<Result<_, _>>()?;
    let rs = paths.as_ref().map_err(Clone::clone)?;
    // Fixed bounded backtracking. Failed proposals never mutate accepted facts.
    let mut last = String::from("coupled step failed");
    for retry in 0..8 {
        match attempt(input, &states, rs, dt, 0.5_f64.powi(retry)) {
            Ok(step) => return Ok(step),
            Err(e) => last = e,
        }
    }
    Err(last)
}

fn attempt(
    input: &[Equipment],
    states: &[Option<State>],
    routes: &[Route],
    dt: f64,
    scale: f64,
) -> Result<FlowStep, String> {
    let mut packets = vec![];
    for route in routes {
        if let Some(p) = transport::plan(input, states, route, dt * scale)? {
            packets.push(p);
        }
    }
    let heat_readings = exchange::solve(input, &mut packets, dt, scale)?;
    let mut devices = input.to_vec();
    let (pump_work_j, rates) = transport::commit(&mut devices, &packets, scale)?;
    readings::populate(&mut devices, input, states, &rates, heat_readings)?;
    let step = FlowStep {
        devices,
        pump_work_j,
    };
    audit(input, &step)?;
    Ok(step)
}
