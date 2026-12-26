//! Per-group routing, step dispatch, conservation checks and pause diagnostics.
use super::{stored_energy_j, thermal, topology, topology::Links, units, water, FlowStep};
use exa_model::{
    Equipment, EquipmentKind, EquipmentReading, OperatingState, ThermalReading, MAX_EQUIPMENT,
};
use std::collections::BTreeMap;
use std::sync::OnceLock;

#[derive(Clone, Debug)]
enum Circuit {
    Water(Vec<water::Path>),
    Thermal(Result<Vec<thermal::Route>, String>),
    Units(Result<Vec<units::Line>, String>),
}

/// Owned by one immutable group. Only geometry determines the routes and
/// unsupported connections. Run controls and state checks on every snapshot.
#[derive(Clone, Debug, Default)]
pub(super) struct RouteCache(OnceLock<Circuit>);

impl RouteCache {
    pub(super) fn solve(&self, batch: &[Equipment], dt: f64, connections: &Links) -> FlowStep {
        match self.propose(batch, dt, connections) {
            Ok(step) => step,
            Err(error) => {
                let mut devices = batch.to_vec();
                for device in &mut devices {
                    diagnostic(device, &error);
                }
                FlowStep {
                    devices,
                    pump_work_j: 0.0,
                }
            }
        }
    }

    fn propose(
        &self,
        batch: &[Equipment],
        dt: f64,
        connections: &Links,
    ) -> Result<FlowStep, String> {
        if batch.iter().any(|d| d.kind.is_planning()) {
            return Err("蒸馏塔尚未运行；连接塔的管组保留事实".into());
        }
        if batch
            .iter()
            .any(|d| d.kind.is_process_unit() && !d.unit_enabled)
        {
            return Err("工艺单元尚未运行；请在设备面板逐台启用".into());
        }
        let circuit = self.0.get_or_init(|| Circuit::trace(batch, connections));
        // Thermal and unit solvers validate live states before reporting a
        // cached route error. This ordering determines the pause diagnostic.
        match circuit {
            Circuit::Water(paths) => water::solve(batch, dt, paths),
            Circuit::Thermal(paths) => thermal::solve_coupled(batch, dt, paths),
            Circuit::Units(paths) => units::solve(batch, dt, paths),
        }
    }
}

impl Circuit {
    fn trace(batch: &[Equipment], connections: &Links) -> Self {
        if batch.iter().any(|d| d.kind.is_process_unit()) {
            Self::Units(units::paths(batch, connections))
        } else if batch
            .iter()
            .any(|d| matches!(d.kind, EquipmentKind::Vessel | EquipmentKind::HeatExchanger))
        {
            Self::Thermal(thermal::routes(batch, connections))
        } else {
            Self::Water(water::paths(batch, connections))
        }
    }
}

fn diagnostic(device: &mut Equipment, error: &str) {
    let status = OperatingState::Paused(error).status();
    device.reading = Some(EquipmentReading {
        temperature_k: None,
        pressure_pa: None,
        volume_m3: 0.0,
        capacity_m3: 0.0,
        flow_m3_s: 0.0,
        status,
        thermal: matches!(
            device.kind,
            EquipmentKind::Vessel
                | EquipmentKind::HeatExchanger
                | EquipmentKind::Condenser
                | EquipmentKind::Reboiler
        )
        .then(ThermalReading::default),
    });
}

pub(super) fn validate_step(count: usize, dt: f64) -> Result<(), String> {
    if count > MAX_EQUIPMENT || !dt.is_finite() || dt <= 0.0 || dt > 0.2 {
        return Err("invalid process step or equipment count".into());
    }
    Ok(())
}

/// Stand-alone callers can pass arbitrary input order. Use the same group
/// planning, conservative solve, and diagnostics as the live authority.
pub fn solve(input: &[Equipment], dt: f64) -> Result<FlowStep, String> {
    validate_step(input.len(), dt)?;
    let mut devices = input.to_vec();
    devices.sort_by_key(|d| d.id);
    let groups = topology(&devices)?;
    if let [group] = groups.as_slice() {
        return group.solve(&devices, dt);
    }
    let mut remaining: BTreeMap<_, _> = devices.into_iter().map(|d| (d.id, d)).collect();
    let mut devices = Vec::with_capacity(input.len());
    let mut work = 0.0;
    for group in groups {
        let batch = group
            .ids()
            .iter()
            .map(|id| remaining.remove(id).ok_or("missing group member"))
            .collect::<Result<Vec<_>, _>>()?;
        let step = group.solve(&batch, dt)?;
        work += step.pump_work_j;
        devices.extend(step.devices);
    }
    devices.sort_by_key(|d| d.id);
    Ok(FlowStep {
        devices,
        pump_work_j: work,
    })
}

impl FlowStep {
    /// Each trial must balance before it can leave the retry loop.
    pub(super) fn checked(
        input: &[Equipment],
        devices: Vec<Equipment>,
        pump_work_j: f64,
    ) -> Result<Self, String> {
        let step = Self {
            devices,
            pump_work_j,
        };
        step.check_conservation(input)?;
        Ok(step)
    }

    /// Recompute material and energy totals in the supplied order. This checks
    /// balances only. The authority must also validate membership, settings and
    /// pump work before comparing a proposal against current equipment.
    pub fn check_conservation<'a>(
        &'a self,
        before: impl IntoIterator<Item = &'a Equipment>,
    ) -> Result<(), &'static str> {
        let mut amounts = BTreeMap::new();
        let initial = accumulate(before, &mut amounts, 0);
        let final_energy = accumulate(&self.devices, &mut amounts, 1);
        if !close(initial + self.pump_work_j, final_energy)
            || amounts.values().any(|&[a, b]| !close(a, b))
        {
            return Err("group conservation check failed");
        }
        Ok(())
    }
}

// Keep separate sums for each side. Accumulating a running difference would
// change rounding and the scale used for the relative tolerance.
fn accumulate<'a>(
    devices: impl IntoIterator<Item = &'a Equipment>,
    amounts: &mut BTreeMap<&'a str, [f64; 2]>,
    side: usize,
) -> f64 {
    devices
        .into_iter()
        .map(|device| {
            for component in &device.contents {
                amounts.entry(&component.material).or_default()[side] += component.moles;
            }
            stored_energy_j(device)
        })
        .sum()
}

fn close(a: f64, b: f64) -> bool {
    a.is_finite() && b.is_finite() && (a - b).abs() <= 1e-8 * a.abs().max(b.abs()).max(1.0)
}
