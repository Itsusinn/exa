//! One zero-holdup liquid junction. One common pressure solves all three
//! branch laws, so changing a receiver pressure affects both product flows.
use super::*;

fn trace(
    ds: &[EquipmentSnapshot],
    connections: &Links,
    tee: usize,
    port: usize,
) -> Result<Line, String> {
    let line = walk(ds, connections, End { device: tee, port })?
        .ok_or("splitter has an unconnected branch")?;
    if !matches!(
        ds[line.b.device].kind,
        EquipmentKind::Tank | EquipmentKind::Vessel
    ) || line.passages.iter().any(|p| {
        !matches!(
            ds[p.device].kind,
            EquipmentKind::Pipe | EquipmentKind::Pump | EquipmentKind::Valve
        )
    }) {
        return Err("splitter needs three separate liquid reservoir branches".into());
    }
    Ok(line)
}

pub(super) fn branches(ds: &[EquipmentSnapshot], connections: &Links) -> Result<Vec<Line>, String> {
    let tees: Vec<_> = ds
        .iter()
        .enumerate()
        .filter(|(_, d)| d.kind == EquipmentKind::Tee)
        .map(|(i, _)| i)
        .collect();
    if tees.len() != 1 {
        return Err("only one splitter per liquid group is supported".into());
    }
    let tee = tees[0];
    let lines: Vec<_> = (0..3)
        .map(|p| trace(ds, connections, tee, p))
        .collect::<Result<_, _>>()?;
    let mut used = BTreeSet::from([tee]);
    let mut ends = BTreeSet::new();
    for line in &lines {
        if !ends.insert(line.b.device) {
            return Err("splitter reservoirs must be independent".into());
        }
        used.insert(line.b.device);
        for p in &line.passages {
            if !used.insert(p.device) {
                return Err("splitter branches share a device".into());
            }
        }
    }
    if used.len() != ds.len() {
        return Err("splitter branch has additional connected equipment".into());
    }
    let water = ds[lines[0].b.device].kind == EquipmentKind::Tank;
    if lines
        .iter()
        .any(|line| (ds[line.b.device].kind == EquipmentKind::Tank) != water)
    {
        return Err("splitter cannot mix water with hydrocarbons".into());
    }
    Ok(lines)
}

pub(super) fn solve(
    ds: &[EquipmentSnapshot],
    states: &[Option<State>],
    lines: &[Line],
    dt: f64,
) -> Result<FlowStep, String> {
    let tee = lines[0].a.device;
    let water = ds[lines[0].b.device].kind == EquipmentKind::Tank;
    let rs: Vec<_> = lines
        .iter()
        .map(|line| resistance(ds, &line.passages))
        .collect::<Result<_, _>>()?;
    if rs.iter().filter(|r| !r.blocked).count() < 2 {
        return commit(ds, states, vec![], BTreeMap::new(), BTreeMap::new(), dt);
    }
    let node_y = f64::from(ports(&ds[tee])[0].position[1]);
    let mut solution = None;
    for source in 0..3 {
        if rs[source].blocked {
            continue;
        }
        let from = lines[source].b;
        let Some(s) = &states[from.device] else {
            continue;
        };
        let rho = if water {
            WATER_DENSITY_KG_M3
        } else {
            let Some(liquid) = s.hydro.as_ref().and_then(|h| h.liquid.as_ref()) else {
                continue;
            };
            phase_density(liquid)
        };
        let heads: Vec<_> = lines
            .iter()
            .enumerate()
            .map(|(i, line)| {
                port_pressure(ds, states, line.b, rho) + rho * G * (port_y(ds, line.b) - node_y)
                    - rs[i].head
            })
            .collect();
        let mut low = heads.iter().copied().fold(f64::INFINITY, f64::min);
        let mut high = heads.iter().copied().fold(f64::NEG_INFINITY, f64::max);
        let flow = |i: usize, p: f64| {
            if rs[i].blocked {
                0.0
            } else {
                ((heads[i] - p) / rs[i].value).clamp(-MAX_FLOW, MAX_FLOW)
            }
        };
        for _ in 0..80 {
            let middle = (low + high) * 0.5;
            if (0..3).map(|i| flow(i, middle)).sum::<f64>() > 0.0 {
                low = middle
            } else {
                high = middle
            }
        }
        let pressure = (low + high) * 0.5;
        let q: Vec<_> = (0..3).map(|i| flow(i, pressure)).collect();
        let tolerance = 1e-10;
        if q.iter().all(|v| v.abs() <= tolerance) {
            return commit(ds, states, vec![], BTreeMap::new(), BTreeMap::new(), dt);
        }
        if q[source] <= tolerance || (0..3).any(|i| i != source && q[i] > tolerance) {
            continue;
        }
        // Branch direction is tee -> reservoir; positive q is the reverse.
        if (0..3).any(|i| {
            q[i].abs() > tolerance && rs[i].pump != 0 && -q[i].signum() != f64::from(rs[i].pump)
        }) {
            continue;
        }
        if solution.replace((source, q, pressure)).is_some() {
            return Err("splitter donor is ambiguous".into());
        }
    }
    let Some((source, q, pressure)) = solution else {
        return Err(
            "splitter requires one liquid inlet; reverse or multiple inlets are unsupported".into(),
        );
    };
    if pressure <= 0.0 || !water && pressure > thermo::MAX_PRESSURE_PA {
        return Err("splitter node pressure outside supported liquid range".into());
    }
    let from = lines[source].b;
    let source_state = states[from.device]
        .as_ref()
        .ok_or("missing splitter donor")?;
    if !water {
        let liquid = source_state
            .hydro
            .as_ref()
            .and_then(|h| h.liquid.as_ref())
            .ok_or("splitter donor has no liquid")?;
        let mass: f64 = liquid
            .amounts
            .iter()
            .zip(thermo::MOLAR_MASS_KG)
            .map(|(n, m)| n * m)
            .sum();
        let inlet_work = rs[source].head.abs() * liquid.volume_m3();
        let node_h = liquid.enthalpy_j() + inlet_work + mass * G * (port_y(ds, from) - node_y);
        if thermo::ph(pressure, node_h, liquid.amounts)?.vapor_fraction() > 1e-8 {
            return Err("splitter pressure drop flashes its liquid inlet; two-phase splitting is unsupported".into());
        }
        for i in 0..3 {
            if i == source || q[i] >= -1e-10 {
                continue;
            }
            let end = lines[i].b;
            let end_p = port_pressure(ds, states, end, phase_density(liquid));
            let end_h = liquid.enthalpy_j()
                + inlet_work
                + rs[i].head.abs() * liquid.volume_m3()
                + mass * G * (port_y(ds, from) - port_y(ds, end));
            if thermo::ph(end_p, end_h, liquid.amounts)?.vapor_fraction() > 1e-8 {
                return Err(
                    "splitter outlet pressure flashes liquid; two-phase branches are unsupported"
                        .into(),
                );
            }
        }
    }
    let available = if water {
        (source_state.volume - tank_area_m2(&ds[from.device]) * 0.5).max(0.0) * 0.01
    } else {
        source_state
            .hydro
            .as_ref()
            .and_then(|h| h.liquid.as_ref())
            .ok_or("splitter donor has no liquid")?
            .volume_m3()
            * 0.01
    };
    let mut allowed_scale = (available / (q[source] * dt)).min(1.0);
    if water {
        for i in 0..3 {
            if i == source || q[i] >= -1e-10 {
                continue;
            }
            let end = lines[i].b.device;
            let capacity =
                tank_capacity_m3(&ds[end]) - states[end].as_ref().map_or(0.0, |s| s.volume);
            allowed_scale = allowed_scale.min(capacity / (-q[i] * dt));
        }
    }
    let mut last = "splitter proposal failed".to_owned();
    for retry in 0..8 {
        let scale = 0.5_f64.powi(retry) * allowed_scale.max(0.0);
        let mut transfers = vec![];
        let mut failed = None;
        for i in 0..3 {
            if i == source || q[i] >= -1e-10 {
                continue;
            }
            let mut upstream = lines[source].passages.clone();
            upstream.reverse();
            for p in &mut upstream {
                p.entry = 1 - p.entry;
                p.direction = -p.direction;
            }
            let mut ps = upstream;
            ps.push(Passage {
                device: tee,
                side: 0,
                entry: lines[source].a.port,
                direction: 1,
            });
            ps.extend(lines[i].passages.clone());
            match transfer(
                ds,
                states,
                from,
                lines[i].b,
                -q[i] * dt * scale,
                dt,
                rs[source].head.abs() + rs[i].head.abs(),
                ps,
                true,
            ) {
                Ok(Some(t)) => transfers.push(t),
                Ok(None) => (),
                Err(e) => {
                    failed = Some(e);
                    break;
                }
            }
        }
        if let Some(e) = failed {
            last = e;
            continue;
        }
        match commit(ds, states, transfers, BTreeMap::new(), BTreeMap::new(), dt) {
            Ok(mut step) => {
                step.devices[tee].reading.as_mut().unwrap().pressure_pa = Some(pressure);
                return Ok(step);
            }
            Err(e) => last = e,
        }
    }
    Err(last)
}
