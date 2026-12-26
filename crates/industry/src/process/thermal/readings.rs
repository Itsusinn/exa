//! Reuse unchanged vessel states and observe the final candidate in device order.
use super::*;
use exa_model::{ReadingQuality, ThermalReading};

pub(super) fn populate(
    ds: &mut [Equipment],
    input: &[Equipment],
    states: &[Option<State>],
    rates: &[f64],
    mut heat_readings: BTreeMap<usize, ThermalReading>,
) -> Result<(), String> {
    for (i, d) in ds.iter_mut().enumerate() {
        let updated;
        let s = if d.contents == input[i].contents
            && d.internal_energy_j == input[i].internal_energy_j
        {
            states[i].as_ref()
        } else {
            updated = state(d)?;
            updated.as_ref()
        };
        let thermal = if d.kind == EquipmentKind::Vessel {
            Some(vessel(s))
        } else {
            heat_readings.remove(&i)
        };
        d.reading = Some(EquipmentReading {
            temperature_k: s.map(|s| s.temperature),
            pressure_pa: s.map(|s| s.pressure),
            volume_m3: s.map_or(0.0, |s| s.volume),
            capacity_m3: if reservoir(d) {
                tank_capacity_m3(d)
            } else {
                0.0
            },
            flow_m3_s: rates[i],
            status: OperatingState::from_flow(rates[i]).status(),
            thermal,
        });
    }
    Ok(())
}

fn vessel(s: Option<&State>) -> ThermalReading {
    let mut r = ThermalReading {
        quality: if s.is_some() {
            ReadingQuality::Available
        } else {
            ReadingQuality::NoFlow
        },
        ..Default::default()
    };
    if let Some(h) = s.and_then(|s| s.hydro.as_ref()) {
        r.liquid_moles = h.liquid.as_ref().map_or([0.0; 2], |p| p.amounts);
        r.vapor_moles = h.vapor.as_ref().map_or([0.0; 2], |p| p.amounts);
        let n: f64 = r.liquid_moles.iter().chain(&r.vapor_moles).sum();
        r.vapor_fraction = Some(r.vapor_moles.iter().sum::<f64>() / n);
    }
    r
}
