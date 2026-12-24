//! Physical coordinates and virtual camera deltas in survival replay evidence.
use anyhow::{ensure, Context, Result};
use serde_json::Value;

pub(super) fn target(l: &Value, name: &str) -> Result<[f64; 2]> {
    if name == "view" {
        ensure!(l["panel"] == "None" && l["consumes"] == false && l["boxes"]["free"].is_array());
        return Ok([640., 400.]);
    }
    let [x, y, u, v]: [f64; 4] = serde_json::from_value(l["boxes"][name].clone())?;
    ensure!(0. <= x && x < u && u <= 1280. && 0. <= y && y < v && v <= 800.);
    Ok([(x + u) / 2., (y + v) / 2.])
}

pub(super) fn aim(e: &Value) -> Result<()> {
    let aim = &e["aim"];
    if aim.is_null() {
        ensure!(e["walk_jump"] == false);
    } else {
        ensure!(aim["virtual"] == "motion");
        let [x, y, z]: [f64; 3] = serde_json::from_value(aim["point"].clone())?;
        let [u, v, w]: [f64; 3] = serde_json::from_value(aim["eye"].clone())?;
        let coord = |key: &str| aim[key].as_f64().context("Missing angle");
        let yaw = (x - u).atan2(w - z);
        let pitch = (y - v).atan2((x - u).hypot(z - w));
        ensure!(
            (coord("yaw")? + 0.0025 * coord("dx")? - yaw).abs() < 0.0001
                && (coord("pitch")? - 0.0025 * coord("dy")? - pitch).abs() < 0.0001
        );
    }
    Ok(())
}
