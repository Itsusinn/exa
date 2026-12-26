//! Match active passages once per attempt. Check settings and exchange heat in device order.
use super::*;
use exa_model::ThermalSettings;

#[derive(Clone, Default)]
struct Channels {
    sides: [Option<usize>; 2],
    duplicate: bool,
}

fn index_channels(ds: &[Equipment], transfers: &[Transfer]) -> Vec<Channels> {
    let mut channels = vec![Channels::default(); ds.len()];
    for (ti, t) in transfers.iter().enumerate() {
        for p in &t.packet.inline {
            if ds[p.device].kind.has_thermal_control() {
                let unit = &mut channels[p.device];
                if unit.sides[p.side].replace(ti).is_some() {
                    // A missing setting or an earlier device error takes precedence.
                    unit.duplicate = true;
                }
            }
        }
    }
    channels
}

type HeatPlan = (BTreeMap<usize, ThermalReading>, BTreeMap<usize, f64>);

pub(super) fn exchange(
    ds: &[Equipment],
    states: &[Option<State>],
    transfers: &mut [Transfer],
    dt: f64,
) -> Result<HeatPlan, String> {
    let channels = index_channels(ds, transfers);
    let mut readings = BTreeMap::new();
    let mut pool_heat = BTreeMap::new();
    for (i, d) in ds
        .iter()
        .enumerate()
        .filter(|(_, d)| d.kind.has_thermal_control())
    {
        let settings = d.thermal.as_ref().ok_or("missing unit heat control")?;
        let mut reading = heat_reading(settings);
        if channels[i].duplicate {
            return Err("multiple streams in one unit passage".into());
        }
        let sides = channels[i].sides;
        for (side, ti) in sides.iter().enumerate() {
            if let Some(ti) = *ti {
                let packet = &transfers[ti].packet;
                reading.flow_m3_s[side] = packet.rate;
                let temp = packet.temperature_at(packet.h)?;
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
                        let q = reboiler_duty(d, s, t, hot, settings, dt, &mut reading)?;
                        t.h -= q;
                        pool_heat.insert(i, q);
                        reading.heat_w = q / dt;
                        reading.outlet_temperature_k[1] = Some(t.temperature_at(t.h)?);
                    }
                }
            }
        } else if let [Some(a), Some(b)] = sides {
            exchange_streams(d.kind, settings, transfers, [a, b], dt, &mut reading)?;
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

fn heat_reading(settings: &ThermalSettings) -> ThermalReading {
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

fn reboiler_duty(
    d: &Equipment,
    s: &State,
    t: &Packet<Vec<Passage>>,
    hot: f64,
    settings: &ThermalSettings,
    dt: f64,
    reading: &mut ThermalReading,
) -> Result<f64, String> {
    let target = hot.min(thermo::MAX_TEMPERATURE_K);
    let amounts = thermo::amounts_from_materials(&d.contents)?;
    let bath_limit = (thermo::tv(target, process_capacity_m3(d), amounts)?.internal_energy_j
        - d.internal_energy_j)
        .max(0.0);
    let water_limit = (t.h - t.enthalpy_at(s.temperature.max(273.15))?).max(0.0);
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
            let target = settings.target_temperature_k.clamp(s.temperature, target);
            let wanted = (thermo::tv(target, process_capacity_m3(d), amounts)?.internal_energy_j
                - d.internal_energy_j)
                .max(0.0);
            reading.control_state = if wanted <= full && target == settings.target_temperature_k {
                ControlState::Regulating
            } else {
                ControlState::Limited
            };
            wanted.min(full)
        }
        HeatControlMode::Off => 0.0,
    };
    Ok(q)
}

fn exchange_streams(
    kind: EquipmentKind,
    settings: &ThermalSettings,
    transfers: &mut [Transfer],
    [a, b]: [usize; 2],
    dt: f64,
    reading: &mut ThermalReading,
) -> Result<(), String> {
    let ta = transfers[a].packet.temperature_at(transfers[a].packet.h)?;
    let tb = transfers[b].packet.temperature_at(transfers[b].packet.h)?;
    reading.quality = ReadingQuality::Available;
    let sign = (tb - ta).signum();
    if settings.mode != HeatControlMode::Off
        && (tb - ta).abs() > 1e-8
        && (kind != EquipmentKind::Condenser || sign < 0.0)
    {
        let min_t = if transfers[a].packet.water > 0.0 && transfers[b].packet.water > 0.0 {
            273.15
        } else {
            thermo::MIN_TEMPERATURE_K
        };
        let max_t = 373.15;
        let target_a = tb.clamp(min_t, max_t);
        let target_b = ta.clamp(min_t, max_t);
        let ca =
            ((transfers[a].packet.enthalpy_at(target_a)? - transfers[a].packet.h) * sign).max(0.0);
        let cb =
            ((transfers[b].packet.h - transfers[b].packet.enthalpy_at(target_b)?) * sign).max(0.0);
        let full = bounded_heat(ca.min(cb), (tb - ta).abs(), UA_W_K, dt);
        let wanted = match settings.mode {
            HeatControlMode::Manual => full * settings.duty_fraction,
            HeatControlMode::OutletTemperature => {
                let target = settings
                    .target_temperature_k
                    .clamp(ta.min(target_a), ta.max(target_a));
                let need = ((transfers[a].packet.enthalpy_at(target)? - transfers[a].packet.h)
                    * sign)
                    .max(0.0);
                reading.control_state = if need <= full && target == settings.target_temperature_k {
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
    Ok(())
}
