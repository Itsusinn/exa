//! Observe and validate the completed candidate, borrowing any unchanged reservoir states.
use super::*;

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
        let mut thermal = heat_readings.remove(&i);
        if matches!(d.kind, EquipmentKind::Vessel | EquipmentKind::Reboiler) {
            let t = thermal.get_or_insert_with(ThermalReading::default);
            t.quality = if s.is_some() {
                ReadingQuality::Available
            } else {
                ReadingQuality::NoFlow
            };
            if let Some(h) = s.and_then(|s| s.hydro.as_ref()) {
                t.liquid_moles = h.liquid.as_ref().map_or([0.0; 2], |p| p.amounts);
                t.vapor_moles = h.vapor.as_ref().map_or([0.0; 2], |p| p.amounts);
                t.vapor_fraction = Some(h.vapor_fraction());
                if d.kind == EquipmentKind::Reboiler {
                    t.outlet_temperature_k[0] = Some(h.temperature_k);
                }
            }
        }
        d.reading = Some(EquipmentReading {
            temperature_k: s.map(|s| s.temperature),
            pressure_pa: s.map(|s| s.pressure),
            volume_m3: s.map_or(0.0, |s| s.volume),
            capacity_m3: if is_reservoir(d) {
                process_capacity_m3(d)
            } else {
                0.0
            },
            flow_m3_s: rates[i],
            status: OperatingState::from_flow(rates[i]).status(),
            thermal,
        });
        if !d.valid() {
            return Err("invalid unit result".into());
        }
    }
    Ok(())
}
