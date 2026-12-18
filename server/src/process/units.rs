//! Bounded unit-operation islands. Reboiler inventory is a UV reservoir; heat
//! passages and the single liquid splitter have zero holdup. All proposals read
//! one snapshot and are committed together after the ordinary conservation audit.
use super::*;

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
    packet: Packet,
    passages: Vec<Passage>,
    volume_m3: f64,
}

fn is_reservoir(d: &EquipmentSnapshot) -> bool {
    matches!(
        d.kind,
        EquipmentKind::Tank | EquipmentKind::Vessel | EquipmentKind::Reboiler
    )
}
fn reservoir_port(d: &EquipmentSnapshot, port: usize) -> bool {
    match d.kind {
        EquipmentKind::Tank | EquipmentKind::Vessel => port < 2,
        EquipmentKind::Reboiler => port < 3,
        _ => false,
    }
}
fn walk(ds: &[EquipmentSnapshot], connections: &Links, a: End) -> Result<Option<Line>, String> {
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

fn lines(ds: &[EquipmentSnapshot], connections: &Links) -> Result<Vec<Line>, String> {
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

#[derive(Clone, Copy)]
struct Resistance {
    value: f64,
    head: f64,
    pump: i8,
    blocked: bool,
}
fn resistance(ds: &[EquipmentSnapshot], ps: &[Passage]) -> Result<Resistance, String> {
    let mut r = Resistance {
        value: 1e6,
        head: 0.0,
        pump: 0,
        blocked: false,
    };
    for p in ps {
        let d = &ds[p.device];
        match d.kind {
            EquipmentKind::Valve => {
                r.blocked |= d.opening == 0.0;
                r.value += 1e6 / d.opening.max(0.001).powi(2);
            }
            EquipmentKind::Pump => {
                r.blocked |= !d.enabled;
                let sign = p.direction * if d.pump_reversed { -1 } else { 1 };
                if r.pump != 0 && r.pump != sign {
                    return Err("opposed pumps in unit line".into());
                }
                r.pump = sign;
                r.head += f64::from(sign) * PUMP_PRESSURE_PA;
                r.value += 1e6;
            }
            _ => r.value += 1e6,
        }
    }
    Ok(r)
}

fn selected_phase<'a>(
    ds: &[EquipmentSnapshot],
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
fn density(ds: &[EquipmentSnapshot], states: &[Option<State>], end: End) -> Option<f64> {
    if ds[end.device].kind == EquipmentKind::Tank {
        Some(WATER_DENSITY_KG_M3)
    } else {
        selected_phase(ds, states, end).map(phase_density)
    }
}
fn port_y(ds: &[EquipmentSnapshot], end: End) -> f64 {
    f64::from(ports(&ds[end.device])[end.port].position[1])
}
fn port_pressure(
    ds: &[EquipmentSnapshot],
    states: &[Option<State>],
    end: End,
    fallback: f64,
) -> f64 {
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
    ds: &[EquipmentSnapshot],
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
    let inline = passages
        .iter()
        .map(|p| (p.device, p.side, p.direction))
        .collect();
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
            inline,
        },
        passages,
        volume_m3: dv,
    }))
}

fn plan_line(
    ds: &[EquipmentSnapshot],
    states: &[Option<State>],
    line: &Line,
    dt: f64,
) -> Result<Option<Transfer>, String> {
    let r = resistance(ds, &line.passages)?;
    if r.blocked {
        return Ok(None);
    }
    let rho_a = density(ds, states, line.a)
        .or_else(|| density(ds, states, line.b))
        .unwrap_or(WATER_DENSITY_KG_M3);
    let rho_b = density(ds, states, line.b)
        .or_else(|| density(ds, states, line.a))
        .unwrap_or(rho_a);
    let base = port_pressure(ds, states, line.a, rho_a) - port_pressure(ds, states, line.b, rho_b)
        + r.head;
    let drive = hydrostatic_drive(base, rho_a, rho_b, port_y(ds, line.a) - port_y(ds, line.b))?;
    let q = (drive / r.value).clamp(-MAX_FLOW, MAX_FLOW);
    if q == 0.0 || r.pump != 0 && q.signum() != f64::from(r.pump) {
        return Ok(None);
    }
    let (from, to, ps) = if q > 0.0 {
        (line.a, line.b, line.passages.clone())
    } else {
        let mut ps = line.passages.clone();
        ps.reverse();
        for p in &mut ps {
            p.entry = ports(&ds[p.device])
                .into_iter()
                .find(|port| usize::from(port.circuit) == p.side && usize::from(port.id) != p.entry)
                .ok_or("missing reverse passage")?
                .id as usize;
            p.direction = -p.direction;
        }
        (line.b, line.a, ps)
    };
    transfer(ds, states, from, to, q.abs() * dt, dt, r.head, ps, false)
}

fn heat_reading(settings: &exa_protocol::ThermalSettings) -> ThermalReading {
    ThermalReading {
        quality: ReadingQuality::NoFlow,
        control_state: match settings.mode {
            HeatControlMode::Off => ControlState::Off,
            HeatControlMode::Manual => ControlState::Manual,
            HeatControlMode::OutletTemperature => ControlState::Limited,
        },
        ..Default::default()
    }
}
fn bounded_heat(capacity: f64, delta_t: f64, ua: f64, dt: f64) -> f64 {
    if capacity <= 0.0 || delta_t <= 0.0 {
        0.0
    } else {
        capacity * (1.0 - (-ua * delta_t * dt / capacity).exp())
    }
}

type HeatPlan = (BTreeMap<usize, ThermalReading>, BTreeMap<usize, f64>);
fn exchange(
    ds: &[EquipmentSnapshot],
    states: &[Option<State>],
    transfers: &mut [Transfer],
    dt: f64,
) -> Result<HeatPlan, String> {
    let mut readings = BTreeMap::new();
    let mut pool_heat = BTreeMap::new();
    for (i, d) in ds.iter().enumerate().filter(|(_, d)| {
        matches!(
            d.kind,
            EquipmentKind::Condenser | EquipmentKind::Reboiler | EquipmentKind::HeatExchanger
        )
    }) {
        let settings = d.thermal.as_ref().ok_or("missing unit heat control")?;
        let mut reading = heat_reading(settings);
        let mut sides = [None; 2];
        for (ti, t) in transfers.iter().enumerate() {
            for p in &t.passages {
                if p.device == i && sides[p.side].replace(ti).is_some() {
                    return Err("multiple streams in one unit passage".into());
                }
            }
        }
        for (side, ti) in sides.iter().enumerate() {
            if let Some(ti) = *ti {
                reading.flow_m3_s[side] = transfers[ti].packet.rate;
                let temp = transfers[ti]
                    .packet
                    .temperature_at(transfers[ti].packet.h)?;
                reading.inlet_temperature_k[side] = Some(temp);
                reading.outlet_temperature_k[side] = Some(temp);
            }
        }
        if d.kind == EquipmentKind::Reboiler {
            if let Some(s) = &states[i] {
                reading.inlet_temperature_k[0] = Some(s.temperature);
                reading.outlet_temperature_k[0] = Some(s.temperature);
                if let (Some(h), Some(ti)) = (&s.hydro, sides[1]) {
                    let t = &mut transfers[ti].packet;
                    let hot = t.temperature_at(t.h)?;
                    reading.quality = ReadingQuality::Available;
                    if settings.mode != HeatControlMode::Off
                        && hot > s.temperature
                        && h.liquid.is_some()
                    {
                        let target = hot.min(thermo::MAX_TEMPERATURE_K);
                        let amounts = thermo::amounts_from_materials(&d.contents)?;
                        let bath_limit = (thermo::tv(target, process_capacity_m3(d), amounts)?
                            .internal_energy_j
                            - d.internal_energy_j)
                            .max(0.0);
                        let water_limit =
                            (t.h - t.enthalpy_at(s.temperature.max(273.15))?).max(0.0);
                        let wet = (s.volume / process_capacity_m3(d)).clamp(0.0, 1.0);
                        let full = bounded_heat(
                            bath_limit.min(water_limit),
                            hot - s.temperature,
                            UA_W_K * wet,
                            dt,
                        );
                        let q = match settings.mode {
                            HeatControlMode::Manual => full * settings.duty_fraction,
                            HeatControlMode::OutletTemperature => {
                                let target =
                                    settings.target_temperature_k.clamp(s.temperature, target);
                                let wanted = (thermo::tv(target, process_capacity_m3(d), amounts)?
                                    .internal_energy_j
                                    - d.internal_energy_j)
                                    .max(0.0);
                                reading.control_state =
                                    if wanted <= full && target == settings.target_temperature_k {
                                        ControlState::Regulating
                                    } else {
                                        ControlState::Limited
                                    };
                                wanted.min(full)
                            }
                            HeatControlMode::Off => 0.0,
                        };
                        t.h -= q;
                        pool_heat.insert(i, q);
                        reading.heat_w = q / dt;
                        reading.outlet_temperature_k[1] = Some(t.temperature_at(t.h)?);
                    }
                }
            }
        } else if let [Some(a), Some(b)] = sides {
            let ta = transfers[a].packet.temperature_at(transfers[a].packet.h)?;
            let tb = transfers[b].packet.temperature_at(transfers[b].packet.h)?;
            reading.quality = ReadingQuality::Available;
            let sign = (tb - ta).signum();
            if settings.mode != HeatControlMode::Off
                && (tb - ta).abs() > 1e-8
                && (d.kind != EquipmentKind::Condenser || sign < 0.0)
            {
                let min_t = if transfers[a].packet.water > 0.0 && transfers[b].packet.water > 0.0 {
                    273.15
                } else {
                    thermo::MIN_TEMPERATURE_K
                };
                let max_t = 373.15;
                let target_a = tb.clamp(min_t, max_t);
                let target_b = ta.clamp(min_t, max_t);
                let ca = ((transfers[a].packet.enthalpy_at(target_a)? - transfers[a].packet.h)
                    * sign)
                    .max(0.0);
                let cb = ((transfers[b].packet.h - transfers[b].packet.enthalpy_at(target_b)?)
                    * sign)
                    .max(0.0);
                let full = bounded_heat(ca.min(cb), (tb - ta).abs(), UA_W_K, dt);
                let wanted = match settings.mode {
                    HeatControlMode::Manual => full * settings.duty_fraction,
                    HeatControlMode::OutletTemperature => {
                        let target = settings
                            .target_temperature_k
                            .clamp(ta.min(target_a), ta.max(target_a));
                        let need = ((transfers[a].packet.enthalpy_at(target)?
                            - transfers[a].packet.h)
                            * sign)
                            .max(0.0);
                        reading.control_state =
                            if need <= full && target == settings.target_temperature_k {
                                ControlState::Regulating
                            } else {
                                ControlState::Limited
                            };
                        need.min(full)
                    }
                    HeatControlMode::Off => 0.0,
                };
                let q = sign * wanted;
                transfers[a].packet.h += q;
                transfers[b].packet.h -= q;
                reading.heat_w = q / dt;
            }
            reading.outlet_temperature_k = [
                Some(transfers[a].packet.temperature_at(transfers[a].packet.h)?),
                Some(transfers[b].packet.temperature_at(transfers[b].packet.h)?),
            ];
        }
        if d.kind == EquipmentKind::Condenser {
            if let Some(a) = sides[0] {
                let p = &transfers[a].packet;
                reading.vapor_fraction =
                    Some(thermo::ph(p.pressure, p.h, p.amounts)?.vapor_fraction());
                if reading.vapor_fraction.is_some_and(|v| v > 1e-8)
                    && settings.mode != HeatControlMode::Off
                    && reading.heat_w == 0.0
                {
                    reading.control_state = ControlState::Limited;
                }
            }
        }
        readings.insert(i, reading);
    }
    Ok((readings, pool_heat))
}

fn commit(
    input: &[EquipmentSnapshot],
    states: &[Option<State>],
    transfers: Vec<Transfer>,
    mut heat_readings: BTreeMap<usize, ThermalReading>,
    pool_heat: BTreeMap<usize, f64>,
    reported_dt: f64,
) -> Result<FlowStep, String> {
    let mut ds = input.to_vec();
    let mut rates = vec![0.0; ds.len()];
    let mut work = 0.0;
    for t in transfers {
        let p = t.packet;
        let before_pe = potential(&ds[p.from]) + potential(&ds[p.to]);
        for (i, sign) in [(p.from, -1.0), (p.to, 1.0)] {
            if p.water > 0.0 {
                let n = water_moles(&ds[i]) + sign * p.water;
                if n < 0.0 {
                    return Err("depleted water inventory".into());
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
                        return Err("depleted hydrocarbon component".into());
                    }
                }
                ds[i].contents = thermo::materials_from_amounts(n);
            }
        }
        ds[p.from].internal_energy_j -= p.base_h;
        ds[p.to].internal_energy_j +=
            p.h + p.work + before_pe - potential(&ds[p.from]) - potential(&ds[p.to]);
        work += p.work;
        let rate = t.volume_m3 / reported_dt;
        rates[p.from] -= rate;
        rates[p.to] += rate;
        for pass in t.passages {
            rates[pass.device] += rate * f64::from(pass.direction);
        }
    }
    for (i, q) in pool_heat {
        ds[i].internal_energy_j += q;
    }
    for (i, d) in ds.iter_mut().enumerate() {
        let s = if d.contents == input[i].contents
            && d.internal_energy_j == input[i].internal_energy_j
        {
            states[i].clone()
        } else {
            state(d)?
        };
        let mut thermal = heat_readings.remove(&i);
        if matches!(d.kind, EquipmentKind::Vessel | EquipmentKind::Reboiler) {
            let t = thermal.get_or_insert_with(ThermalReading::default);
            t.quality = if s.is_some() {
                ReadingQuality::Available
            } else {
                ReadingQuality::NoFlow
            };
            if let Some(h) = s.as_ref().and_then(|s| s.hydro.as_ref()) {
                t.liquid_moles = h.liquid.as_ref().map_or([0.0; 2], |p| p.amounts);
                t.vapor_moles = h.vapor.as_ref().map_or([0.0; 2], |p| p.amounts);
                t.vapor_fraction = Some(h.vapor_fraction());
                if d.kind == EquipmentKind::Reboiler {
                    t.outlet_temperature_k[0] = Some(h.temperature_k);
                }
            }
        }
        d.reading = Some(EquipmentReading {
            temperature_k: s.as_ref().map(|s| s.temperature),
            pressure_pa: s.as_ref().map(|s| s.pressure),
            volume_m3: s.as_ref().map_or(0.0, |s| s.volume),
            capacity_m3: if is_reservoir(d) {
                process_capacity_m3(d)
            } else {
                0.0
            },
            flow_m3_s: rates[i],
            status: if rates[i] == 0.0 { "idle" } else { "flowing" }.into(),
            thermal,
        });
        if !d.valid() {
            return Err("invalid unit result".into());
        }
    }
    let step = FlowStep {
        devices: ds,
        pump_work_j: work,
    };
    audit(input, &step)?;
    Ok(step)
}

pub(super) fn paths(input: &[EquipmentSnapshot], connections: &Links) -> Result<Vec<Line>, String> {
    if input.iter().any(|d| d.kind == EquipmentKind::Tee) {
        splitter::branches(input, connections)
    } else {
        lines(input, connections)
    }
}

pub(super) fn solve(
    input: &[EquipmentSnapshot],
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
        let result = (|| {
            let mut transfers = lines
                .iter()
                .map(|line| plan_line(input, &states, line, step_dt))
                .collect::<Result<Vec<_>, _>>()?
                .into_iter()
                .flatten()
                .collect::<Vec<_>>();
            let (mut readings, pool_heat) = exchange(input, &states, &mut transfers, step_dt)?;
            for reading in readings.values_mut() {
                reading.heat_w *= step_dt / dt;
                reading.flow_m3_s = reading.flow_m3_s.map(|v| v * step_dt / dt);
            }
            commit(input, &states, transfers, readings, pool_heat, dt)
        })();
        match result {
            Ok(step) => return Ok(step),
            Err(e) => last = e,
        }
    }
    Err(last)
}

#[path = "splitter.rs"]
mod splitter;

#[cfg(test)]
#[path = "unit_tests.rs"]
mod tests;
