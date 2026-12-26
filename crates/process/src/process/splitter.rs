//! One zero-holdup liquid junction. One common pressure solves all three
//! branch laws, so changing a receiver pressure affects both product flows.
use super::*;

fn trace(ds: &[Equipment], connections: &Links, tee: usize, port: usize) -> Result<Line, String> {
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

pub(super) fn branches(ds: &[Equipment], connections: &Links) -> Result<Vec<Line>, String> {
    let mut tees = ds
        .iter()
        .enumerate()
        .filter_map(|(i, d)| (d.kind == EquipmentKind::Tee).then_some(i));
    let (Some(tee), None) = (tees.next(), tees.next()) else {
        return Err("only one splitter per liquid group is supported".into());
    };
    let lines = vec![
        trace(ds, connections, tee, 0)?,
        trace(ds, connections, tee, 1)?,
        trace(ds, connections, tee, 2)?,
    ];
    // A traced reservoir cannot also be a passage or the tee.
    let mut used = vec![false; ds.len()];
    used[tee] = true;
    for line in &lines {
        if used[line.b.device] {
            return Err("splitter reservoirs must be independent".into());
        }
        used[line.b.device] = true;
        for p in &line.passages {
            if used[p.device] {
                return Err("splitter branches share a device".into());
            }
            used[p.device] = true;
        }
    }
    if used.contains(&false) {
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

const FLOW_TOLERANCE: f64 = 1e-10;

struct Split {
    source: usize,
    q: [f64; 3],
    pressure: f64,
}

impl Split {
    fn outlets(&self) -> impl Iterator<Item = usize> + '_ {
        (0..3).filter(|&i| !(i == self.source || self.q[i] >= -FLOW_TOLERANCE))
    }
}

struct Junction<'a> {
    ds: &'a [Equipment],
    states: &'a [Option<State>],
    lines: &'a [Line; 3],
    rs: [Resistance; 3],
    water: bool,
    node_y: f64,
}

fn balance(heads: [f64; 3], rs: &[Resistance; 3]) -> (f64, [f64; 3]) {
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
    let q = std::array::from_fn(|i| flow(i, pressure));
    (pressure, q)
}

impl Junction<'_> {
    fn select_source(&self) -> Result<Option<Split>, String> {
        let mut solution = None;
        for source in 0..3 {
            if self.rs[source].blocked {
                continue;
            }
            let from = self.lines[source].b;
            let Some(s) = &self.states[from.device] else {
                continue;
            };
            let rho = if self.water {
                WATER_DENSITY_KG_M3
            } else {
                let Some(liquid) = s.hydro.as_ref().and_then(|h| h.liquid.as_ref()) else {
                    continue;
                };
                phase_density(liquid)
            };
            let heads = std::array::from_fn(|i| {
                let end = self.lines[i].b;
                port_pressure(self.ds, self.states, end, rho)
                    + rho * G * (port_y(self.ds, end) - self.node_y)
                    - self.rs[i].head
            });
            let (pressure, q) = balance(heads, &self.rs);
            if q.iter().all(|v| v.abs() <= FLOW_TOLERANCE) {
                return Ok(None);
            }
            if q[source] <= FLOW_TOLERANCE || (0..3).any(|i| i != source && q[i] > FLOW_TOLERANCE) {
                continue;
            }
            // Branch direction is tee -> reservoir; positive q is the reverse.
            if (0..3).any(|i| {
                q[i].abs() > FLOW_TOLERANCE
                    && self.rs[i].pump != 0
                    && -q[i].signum() != f64::from(self.rs[i].pump)
            }) {
                continue;
            }
            let candidate = Split {
                source,
                q,
                pressure,
            };
            if solution.replace(candidate).is_some() {
                return Err("splitter donor is ambiguous".into());
            }
        }
        if solution.is_none() {
            return Err(
                "splitter requires one liquid inlet; reverse or multiple inlets are unsupported"
                    .into(),
            );
        }
        Ok(solution)
    }

    fn validate_liquid(&self, split: &Split, liquid: &thermo::Phase) -> Result<(), String> {
        let from = self.lines[split.source].b;
        let mass: f64 = liquid
            .amounts
            .iter()
            .zip(thermo::MOLAR_MASS_KG)
            .map(|(n, m)| n * m)
            .sum();
        let inlet_work = self.rs[split.source].head.abs() * liquid.volume_m3();
        let node_h =
            liquid.enthalpy_j() + inlet_work + mass * G * (port_y(self.ds, from) - self.node_y);
        if thermo::ph(split.pressure, node_h, liquid.amounts)?.vapor_fraction() > 1e-8 {
            return Err("splitter pressure drop flashes its liquid inlet; two-phase splitting is unsupported".into());
        }
        for i in split.outlets() {
            let end = self.lines[i].b;
            let end_p = port_pressure(self.ds, self.states, end, phase_density(liquid));
            let end_h = liquid.enthalpy_j()
                + inlet_work
                + self.rs[i].head.abs() * liquid.volume_m3()
                + mass * G * (port_y(self.ds, from) - port_y(self.ds, end));
            if thermo::ph(end_p, end_h, liquid.amounts)?.vapor_fraction() > 1e-8 {
                return Err(
                    "splitter outlet pressure flashes liquid; two-phase branches are unsupported"
                        .into(),
                );
            }
        }
        Ok(())
    }

    fn allowed_scale(&self, split: &Split, dt: f64) -> Result<f64, String> {
        let from = self.lines[split.source].b;
        let source_state = self.states[from.device]
            .as_ref()
            .ok_or("missing splitter donor")?;
        let available = if self.water {
            (source_state.volume - tank_area_m2(&self.ds[from.device]) * 0.5).max(0.0) * 0.01
        } else {
            let liquid = source_state
                .hydro
                .as_ref()
                .and_then(|h| h.liquid.as_ref())
                .ok_or("splitter donor has no liquid")?;
            self.validate_liquid(split, liquid)?;
            liquid.volume_m3() * 0.01
        };
        let mut allowed_scale = (available / (split.q[split.source] * dt)).min(1.0);
        if self.water {
            for i in split.outlets() {
                let end = self.lines[i].b.device;
                let capacity = tank_capacity_m3(&self.ds[end])
                    - self.states[end].as_ref().map_or(0.0, |s| s.volume);
                allowed_scale = allowed_scale.min(capacity / (-split.q[i] * dt));
            }
        }
        Ok(allowed_scale)
    }

    fn propose(&self, split: &Split, dt: f64, scale: f64) -> Result<FlowStep, String> {
        let inlet = &self.lines[split.source];
        let mut transfers = vec![];
        for i in split.outlets() {
            let outlet = &self.lines[i];
            let ps = passages(inlet, outlet);
            if let Some(t) = transfer(
                self.ds,
                self.states,
                inlet.b,
                outlet.b,
                -split.q[i] * dt * scale,
                dt,
                self.rs[split.source].head.abs() + self.rs[i].head.abs(),
                ps,
                true,
            )? {
                transfers.push(t);
            }
        }
        commit(
            self.ds,
            self.states,
            transfers,
            BTreeMap::new(),
            BTreeMap::new(),
            dt,
        )
    }
}

fn passages(inlet: &Line, outlet: &Line) -> Vec<Passage> {
    let mut ps = Vec::with_capacity(inlet.passages.len() + 1 + outlet.passages.len());
    for p in inlet.passages.iter().rev() {
        ps.push(Passage {
            entry: 1 - p.entry,
            direction: -p.direction,
            ..*p
        });
    }
    ps.push(Passage {
        device: inlet.a.device,
        side: 0,
        entry: inlet.a.port,
        direction: 1,
    });
    ps.extend_from_slice(&outlet.passages);
    ps
}

pub(super) fn solve(
    ds: &[Equipment],
    states: &[Option<State>],
    lines: &[Line],
    dt: f64,
) -> Result<FlowStep, String> {
    let lines: &[Line; 3] = lines.try_into().expect("three traced splitter branches");
    let tee = lines[0].a.device;
    let water = ds[lines[0].b.device].kind == EquipmentKind::Tank;
    let rs = [
        resistance(ds, &lines[0].passages)?,
        resistance(ds, &lines[1].passages)?,
        resistance(ds, &lines[2].passages)?,
    ];
    if rs.iter().filter(|r| !r.blocked).count() < 2 {
        return commit(ds, states, vec![], BTreeMap::new(), BTreeMap::new(), dt);
    }
    let junction = Junction {
        ds,
        states,
        lines,
        rs,
        water,
        node_y: f64::from(ports(&ds[tee])[0].position[1]),
    };
    let Some(split) = junction.select_source()? else {
        return commit(ds, states, vec![], BTreeMap::new(), BTreeMap::new(), dt);
    };
    let pressure = split.pressure;
    if pressure <= 0.0 || !water && pressure > thermo::MAX_PRESSURE_PA {
        return Err("splitter node pressure outside supported liquid range".into());
    }
    let allowed_scale = junction.allowed_scale(&split, dt)?;
    let mut last = "splitter proposal failed".to_owned();
    for retry in 0..8 {
        let scale = 0.5_f64.powi(retry) * allowed_scale.max(0.0);
        match junction.propose(&split, dt, scale) {
            Ok(mut step) => {
                step.devices[tee].reading.as_mut().unwrap().pressure_pa = Some(pressure);
                return Ok(step);
            }
            Err(e) => last = e,
        }
    }
    Err(last)
}
