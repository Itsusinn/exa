//! Bounded unit-operation islands. Reboiler inventory is a UV reservoir; heat
//! passages and the single liquid splitter have zero holdup. All proposals read
//! one snapshot and are committed together after the ordinary conservation audit.
use super::*;
use super::{hydraulics::Resistance, solver::audit, topology::Links};
use exa_model::{ControlState, HeatControlMode, ReadingQuality, ThermalReading};

mod heat;
mod readings;
mod transport;

use heat::exchange;
use transport::plan_line;

const UA_W_K: f64 = 1500.0;
const REBOILER_LIQUID_HEIGHT_M: f64 = 1.5;

#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord)]
struct End {
    device: usize,
    port: usize,
}
#[derive(Clone, Debug)]
struct Passage {
    device: usize,
    side: usize,
    entry: usize,
    direction: i8,
}
#[derive(Clone, Debug)]
pub(super) struct Line {
    a: End,
    b: End,
    passages: Vec<Passage>,
}
#[derive(Clone)]
struct Transfer {
    packet: Packet<Vec<Passage>>,
    volume_m3: f64,
}

fn is_reservoir(d: &Equipment) -> bool {
    matches!(
        d.kind,
        EquipmentKind::Tank | EquipmentKind::Vessel | EquipmentKind::Reboiler
    )
}
fn reservoir_port(d: &Equipment, port: usize) -> bool {
    match d.kind {
        EquipmentKind::Tank | EquipmentKind::Vessel => port < 2,
        EquipmentKind::Reboiler => port < 3,
        _ => false,
    }
}
fn walk(ds: &[Equipment], connections: &Links, a: End) -> Result<Option<Line>, String> {
    let mut next = connections[a.device][a.port];
    let mut seen = BTreeSet::new();
    let mut passages = vec![];
    while let Some((device, port)) = next {
        if reservoir_port(&ds[device], port) {
            let b = End { device, port };
            if a.device == b.device {
                return Err("unit line returns to its own reservoir".into());
            }
            return Ok(Some(Line { a, b, passages }));
        }
        let all = ports(&ds[device]);
        let entry = &all[port];
        if !seen.insert((device, entry.circuit)) {
            return Err("unit line has a closed loop".into());
        }
        if !matches!(
            ds[device].kind,
            EquipmentKind::Pipe
                | EquipmentKind::Pump
                | EquipmentKind::Valve
                | EquipmentKind::HeatExchanger
                | EquipmentKind::Condenser
                | EquipmentKind::Reboiler
        ) {
            return Err("unsupported junction in unit line".into());
        }
        let exits: Vec<_> = all
            .iter()
            .filter(|p| p.circuit == entry.circuit && usize::from(p.id) != port)
            .collect();
        if exits.len() != 1 {
            return Err("unit passage must have exactly two ports".into());
        }
        let exit = usize::from(exits[0].id);
        passages.push(Passage {
            device,
            side: usize::from(entry.circuit),
            entry: port,
            direction: if port < exit { 1 } else { -1 },
        });
        next = connections[device][exit];
    }
    Ok(None)
}

fn lines(ds: &[Equipment], connections: &Links) -> Result<Vec<Line>, String> {
    let mut result = vec![];
    for (device, d) in ds.iter().enumerate().filter(|(_, d)| is_reservoir(d)) {
        for port in 0..ports(d).len() {
            if !reservoir_port(d, port) {
                continue;
            }
            if let Some(line) = walk(ds, connections, End { device, port })? {
                if line.a < line.b {
                    let water = ds[line.a.device].kind == EquipmentKind::Tank;
                    if water != (ds[line.b.device].kind == EquipmentKind::Tank) {
                        return Err(
                            "water and hydrocarbon process ports cannot be connected".into()
                        );
                    }
                    let mut exchangers = 0;
                    for p in &line.passages {
                        match ds[p.device].kind {
                            EquipmentKind::Condenser => {
                                if water != (p.side == 1) {
                                    return Err(
                                        "condenser process needs hydrocarbons; utility needs water"
                                            .into(),
                                    );
                                }
                                exchangers += 1;
                            }
                            EquipmentKind::Reboiler => {
                                if p.side != 1 || !water {
                                    return Err(
                                        "reboiler heating passage needs liquid water".into()
                                    );
                                }
                                exchangers += 1;
                            }
                            EquipmentKind::HeatExchanger => exchangers += 1,
                            _ => (),
                        }
                    }
                    if exchangers > 1 {
                        return Err("multiple heat units on one line are unsupported".into());
                    }
                    result.push(line);
                }
            }
        }
    }
    Ok(result)
}

fn resistance(ds: &[Equipment], ps: &[Passage]) -> Result<Resistance, String> {
    let mut line = Resistance::new();
    for p in ps {
        line.include(&ds[p.device], p.direction)
            .map_err(|_| "opposed pumps in unit line")?;
    }
    Ok(line)
}

fn selected_phase<'a>(
    ds: &[Equipment],
    states: &'a [Option<State>],
    end: End,
) -> Option<&'a thermo::Phase> {
    let h = states[end.device].as_ref()?.hydro.as_ref()?;
    match (ds[end.device].kind, end.port) {
        (EquipmentKind::Reboiler, 2) => h.vapor.as_ref(),
        (EquipmentKind::Reboiler, _) => h.liquid.as_ref(),
        _ => h.liquid.as_ref().or(h.vapor.as_ref()),
    }
}
fn phase_density(phase: &thermo::Phase) -> f64 {
    phase
        .amounts
        .iter()
        .zip(thermo::MOLAR_MASS_KG)
        .map(|(n, m)| n * m)
        .sum::<f64>()
        / phase.volume_m3()
}
fn density(ds: &[Equipment], states: &[Option<State>], end: End) -> Option<f64> {
    if ds[end.device].kind == EquipmentKind::Tank {
        Some(WATER_DENSITY_KG_M3)
    } else {
        selected_phase(ds, states, end).map(phase_density)
    }
}
fn port_y(ds: &[Equipment], end: End) -> f64 {
    f64::from(ports(&ds[end.device])[end.port].position[1])
}
fn port_pressure(ds: &[Equipment], states: &[Option<State>], end: End, fallback: f64) -> f64 {
    let d = &ds[end.device];
    let Some(s) = &states[end.device] else {
        return if d.kind == EquipmentKind::Tank {
            ATM
        } else {
            0.0
        };
    };
    if d.kind == EquipmentKind::Tank {
        return s.pressure;
    }
    if d.kind == EquipmentKind::Reboiler && end.port == 2 {
        return s.pressure;
    }
    let area = if d.kind == EquipmentKind::Reboiler {
        process_capacity_m3(d) / REBOILER_LIQUID_HEIGHT_M
    } else {
        tank_area_m2(d)
    };
    let nozzle = port_y(ds, end) - f64::from(d.origin[1]);
    s.pressure
        + density(ds, states, end).unwrap_or(fallback) * G * (s.volume / area - nozzle).max(0.0)
}

#[allow(clippy::too_many_arguments)]
fn transfer(
    ds: &[Equipment],
    states: &[Option<State>],
    from: End,
    to: End,
    mut dv: f64,
    dt: f64,
    pump_head: f64,
    passages: Vec<Passage>,
    liquid_only: bool,
) -> Result<Option<Transfer>, String> {
    let Some(s) = &states[from.device] else {
        return Ok(None);
    };
    if ds[from.device].kind == EquipmentKind::Reboiler && from.port == 0 {
        return Err("reboiler feed port cannot discharge".into());
    }
    if ds[to.device].kind == EquipmentKind::Reboiler && to.port != 0 {
        return Err("reboiler phase outlets cannot accept reverse flow".into());
    }
    let (amounts, water, h) = if let Some(hydro) = &s.hydro {
        let Some(phase) = selected_phase(ds, states, from) else {
            return Ok(None);
        };
        let vapor = ds[from.device].kind == EquipmentKind::Reboiler && from.port == 2
            || hydro.liquid.is_none();
        if vapor && ds[to.device].kind == EquipmentKind::Reboiler {
            return Err("reboiler feed inlet requires liquid".into());
        }
        if vapor && (pump_head != 0.0 || liquid_only) {
            return Err("liquid pump or splitter cannot transport vapor".into());
        }
        for p in &passages {
            if ds[p.device].kind == EquipmentKind::Condenser
                && p.side == 0
                && (p.entry != 0 || !vapor)
            {
                return Err("condenser process inlet needs forward vapor flow".into());
            }
        }
        dv = dv.min(phase.volume_m3() * 0.01);
        let dn = dv / phase.molar_volume_m3;
        (
            phase.amounts.map(|n| n * dn / phase.moles()),
            0.0,
            dn * phase.molar_enthalpy_j,
        )
    } else {
        let available = (s.volume - tank_area_m2(&ds[from.device]) * 0.5).max(0.0);
        let capacity =
            tank_capacity_m3(&ds[to.device]) - states[to.device].as_ref().map_or(0.0, |s| s.volume);
        dv = dv.min(available * 0.01).min(capacity);
        let n = dv * WATER_DENSITY_KG_M3 / WATER_MOLAR_MASS_KG;
        (
            [0.0; 2],
            n,
            ds[from.device].internal_energy_j * n / water_moles(&ds[from.device]),
        )
    };
    if dv <= 0.0 {
        return Ok(None);
    }
    Ok(Some(Transfer {
        packet: Packet {
            from: from.device,
            to: to.device,
            amounts,
            water,
            h,
            base_h: h,
            pressure: s.pressure,
            work: dv * pump_head.abs(),
            rate: dv / dt,
            inline: passages,
        },
        volume_m3: dv,
    }))
}

fn commit(
    input: &[Equipment],
    states: &[Option<State>],
    transfers: Vec<Transfer>,
    heat_readings: BTreeMap<usize, ThermalReading>,
    pool_heat: BTreeMap<usize, f64>,
    reported_dt: f64,
) -> Result<FlowStep, String> {
    let mut ds = input.to_vec();
    let (work, rates) = transport::apply(&mut ds, transfers, reported_dt)?;
    for (i, q) in pool_heat {
        ds[i].internal_energy_j += q;
    }
    readings::populate(&mut ds, input, states, &rates, heat_readings)?;
    let step = FlowStep {
        devices: ds,
        pump_work_j: work,
    };
    audit(input, &step)?;
    Ok(step)
}

pub(super) fn paths(input: &[Equipment], connections: &Links) -> Result<Vec<Line>, String> {
    if input.iter().any(|d| d.kind == EquipmentKind::Tee) {
        splitter::branches(input, connections)
    } else {
        lines(input, connections)
    }
}

pub(super) fn solve(
    input: &[Equipment],
    dt: f64,
    paths: &Result<Vec<Line>, String>,
) -> Result<FlowStep, String> {
    let states: Vec<_> = input.iter().map(state).collect::<Result<_, _>>()?;
    let lines = paths.as_ref().map_err(Clone::clone)?;
    if input.iter().any(|d| d.kind == EquipmentKind::Tee) {
        return splitter::solve(input, &states, lines, dt);
    }
    let mut last = "unit proposal failed".to_owned();
    for retry in 0..8 {
        let step_dt = dt * 0.5_f64.powi(retry);
        match attempt(input, &states, lines, step_dt, dt) {
            Ok(step) => return Ok(step),
            Err(e) => last = e,
        }
    }
    Err(last)
}

fn attempt(
    input: &[Equipment],
    states: &[Option<State>],
    lines: &[Line],
    step_dt: f64,
    dt: f64,
) -> Result<FlowStep, String> {
    let mut transfers = Vec::new();
    for line in lines {
        if let Some(t) = plan_line(input, states, line, step_dt)? {
            transfers.push(t);
        }
    }
    let (mut readings, pool_heat) = exchange(input, states, &mut transfers, step_dt)?;
    // A shortened candidate still reports averages over the requested duration.
    for reading in readings.values_mut() {
        reading.heat_w *= step_dt / dt;
        reading.flow_m3_s = reading.flow_m3_s.map(|v| v * step_dt / dt);
    }
    commit(input, states, transfers, readings, pool_heat, dt)
}

#[path = "splitter.rs"]
mod splitter;

#[cfg(test)]
#[path = "unit_tests.rs"]
mod tests;
