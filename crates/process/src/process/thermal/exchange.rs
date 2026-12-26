//! Match active passages once per candidate, then exchange heat in device order.
use super::{Equipment, EquipmentKind, RoutedPacket};
use exa_model::{ControlState, HeatControlMode, ReadingQuality, ThermalReading, ThermalSettings};
use std::collections::BTreeMap;

#[derive(Clone, Copy)]
struct Passage {
    packet: usize,
    direction: i8,
}

#[derive(Clone, Default)]
struct Channels {
    sides: [Option<Passage>; 2],
    ambiguous: bool,
}

fn index_channels(input: &[Equipment], packets: &[RoutedPacket<'_>]) -> Vec<Channels> {
    let mut channels = vec![Channels::default(); input.len()];
    for (packet, p) in packets.iter().enumerate() {
        for &(i, side, direction) in p.inline {
            if input[i].kind == EquipmentKind::HeatExchanger {
                let passage = Passage { packet, direction };
                if channels[i].sides[side].replace(passage).is_some() {
                    // Defer this error until the device's settings have been checked.
                    channels[i].ambiguous = true;
                }
            }
        }
    }
    channels
}

pub(super) fn solve(
    input: &[Equipment],
    packets: &mut [RoutedPacket<'_>],
    dt: f64,
    scale: f64,
) -> Result<BTreeMap<usize, ThermalReading>, String> {
    let channels = index_channels(input, packets);
    let mut heat_readings = BTreeMap::new();
    for (i, d) in input
        .iter()
        .enumerate()
        .filter(|(_, d)| d.kind == EquipmentKind::HeatExchanger)
    {
        let settings = d.thermal.as_ref().ok_or("missing heat settings")?;
        if channels[i].ambiguous {
            return Err("ambiguous heat passage".into());
        }
        let reading = exchange(settings, channels[i].sides, packets, dt, scale)?;
        heat_readings.insert(i, reading);
    }
    Ok(heat_readings)
}

fn exchange(
    settings: &ThermalSettings,
    sides: [Option<Passage>; 2],
    packets: &mut [RoutedPacket<'_>],
    dt: f64,
    scale: f64,
) -> Result<ThermalReading, String> {
    let mut reading = ThermalReading {
        quality: ReadingQuality::NoFlow,
        control_state: match settings.mode {
            HeatControlMode::Off => ControlState::Off,
            HeatControlMode::Manual => ControlState::Manual,
            HeatControlMode::OutletTemperature => ControlState::Limited,
        },
        ..Default::default()
    };
    for (side, passage) in sides.iter().enumerate() {
        if let Some(passage) = passage {
            let p = &packets[passage.packet];
            reading.inlet_temperature_k[side] = Some(p.temperature_at(p.h)?);
            reading.flow_m3_s[side] = p.rate * scale * f64::from(passage.direction);
        }
    }
    reading.outlet_temperature_k = reading.inlet_temperature_k;
    let ([Some(left), Some(right)], [Some(ta), Some(tb)]) = (sides, reading.inlet_temperature_k)
    else {
        return Ok(reading);
    };
    reading.quality = ReadingQuality::Available;
    if settings.mode != HeatControlMode::Off && (tb - ta).abs() > 1e-8 {
        let (a, b) = (left.packet, right.packet);
        let direction = |p: Passage| packets[p.packet].rate.signum() * f64::from(p.direction);
        let counter = direction(left) != direction(right);
        let full = full_duty_j([&packets[a], &packets[b]], [ta, tb], counter, dt, scale)?;
        let sign = (tb - ta).signum();
        let wanted = match settings.mode {
            HeatControlMode::Manual => full * settings.duty_fraction,
            HeatControlMode::OutletTemperature => {
                let target = settings.target_temperature_k.clamp(ta.min(tb), ta.max(tb));
                let h = packets[a].enthalpy_at(target)?;
                let need = ((h - packets[a].h) * sign).max(0.0);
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
        packets[a].h += q;
        packets[b].h -= q;
        reading.heat_w = q / dt;
        // The finite stream capacities may be nonlinear near phase change.
        let oa = packets[a].temperature_at(packets[a].h)?;
        let ob = packets[b].temperature_at(packets[b].h)?;
        if oa < ta.min(tb) - 1e-5
            || oa > ta.max(tb) + 1e-5
            || ob < ta.min(tb) - 1e-5
            || ob > ta.max(tb) + 1e-5
        {
            return Err("heat outlet exceeds inlet bounds".into());
        }
        reading.outlet_temperature_k = [Some(oa), Some(ob)];
    }
    Ok(reading)
}

// Secant heat capacities include latent heat. Epsilon-NTU bounds finite-UA duty.
fn full_duty_j(
    [a, b]: [&RoutedPacket<'_>; 2],
    [ta, tb]: [f64; 2],
    counter: bool,
    dt: f64,
    scale: f64,
) -> Result<f64, String> {
    let max_a = (a.enthalpy_at(tb)? - a.h).abs();
    let max_b = (b.enthalpy_at(ta)? - b.h).abs();
    let minimum = max_a.min(max_b);
    let maximum = max_a.max(max_b);
    let ratio = if maximum > 0.0 {
        minimum / maximum
    } else {
        0.0
    };
    let ntu = if minimum > 0.0 {
        1500.0 * (tb - ta).abs() * dt * scale / minimum
    } else {
        0.0
    };
    let effectiveness = if counter {
        if (1.0 - ratio).abs() < 1e-8 {
            ntu / (1.0 + ntu)
        } else {
            let e = (-ntu * (1.0 - ratio)).exp();
            (1.0 - e) / (1.0 - ratio * e)
        }
    } else {
        (1.0 - (-ntu * (1.0 + ratio)).exp()) / (1.0 + ratio)
    };
    Ok(minimum * effectiveness)
}
