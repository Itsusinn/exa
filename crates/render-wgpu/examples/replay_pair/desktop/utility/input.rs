use super::*;

fn rect(v: &Value) -> Result<[f64; 4]> {
    let [x, y, u, b] = serde_json::from_value(v.clone())?;
    ensure!(x >= 0. && y >= 0. && x < u && y < b && u <= 1280. && b <= 800.);
    Ok([x, y, u, b])
}

#[derive(Default)]
pub(super) struct Pointer {
    hover: Option<(&'static str, [f64; 2])>,
    held: Option<&'static str>,
}

fn center(layout: &Value, target: &str) -> Result<[f64; 2]> {
    let boxes = &layout["boxes"];
    if target == "视角" {
        ensure!(layout["panel"] == "None" && layout["consumes"] == false);
        rect(&boxes["free"])?;
        return Ok([640., 400.]);
    }
    ensure!(layout["consumes"] == true && layout["panel"] != "None");
    let [x, y, u, v] = rect(&boxes[target])?;
    Ok([(x + u) * 0.5, (y + v) * 0.5])
}

impl Pointer {
    pub fn hover(&mut self, layout: &Value, target: &'static str) -> Result<Value> {
        ensure!(self.held.is_none() && self.hover.is_none());
        let point = center(layout, target)?;
        self.hover = Some((target, point));
        Ok(json!({"virtual":"hover","target":target,"pixel":point}))
    }

    pub fn down(&mut self, layout: &Value, target: &'static str) -> Result<Value> {
        let (name, point) = self.hover.take().context("pointer missed target")?;
        ensure!(name == target && self.held.is_none());
        let current = center(layout, target)?;
        ensure!(close(point, current), "target moved before press");
        self.held = Some(target);
        let used = target != "视角";
        Ok(json!({"virtual":"left-down","pixel":point,"target":target,
            "ui_consumed":used,"handled":used}))
    }

    pub fn up(&mut self, target: &str) -> Result<Value> {
        ensure!(self.held.take() == Some(target), "unpaired release");
        Ok(json!({"virtual":"left-up","target":target}))
    }
}

fn close(a: [f64; 2], b: [f64; 2]) -> bool {
    // Both coordinates are f32. Allow only rounding from centre addition.
    a.into_iter().zip(b).all(|(x, y)| (x - y).abs() < 0.0002)
}

pub(super) fn motion(last: &mut Option<[f64; 2]>, point: [f32; 3], row: &Value) -> Result<Value> {
    ensure!(serde_json::from_value::<[f32; 3]>(row["point"].clone())? == point);
    let eye = serde_json::from_value::<[f32; 3]>(row["eye"].clone())?;
    ensure!(eye.into_iter().chain(point).all(f32::is_finite));
    ensure!(eye[0] == 31.5 && eye[2] == 33.5 && (111.0..112.0).contains(&eye[1]));
    let az = row["yaw"].as_f64().context("camera yaw")?;
    let el = row["pitch"].as_f64().context("camera pitch")?;
    let tau = std::f64::consts::TAU;
    ensure!((0.0..tau).contains(&az) && el.abs() <= 1.450001);
    if let Some([a, b]) = *last {
        let delta = (az - a).rem_euclid(tau);
        ensure!(delta.min(tau - delta) < 1e-5 && (el - b).abs() < 1e-5);
    }
    let [x, y, z] = std::array::from_fn(|i| f64::from(point[i] - eye[i]));
    ensure!(x.hypot(z).hypot(y) > 0.);
    let yaw = x.atan2(-z);
    let pitch = y.atan2(x.hypot(z));
    let dx = row["dx"].as_f64().context("horizontal motion")?;
    let dy = row["dy"].as_f64().context("vertical motion")?;
    ensure!((az + dx * 0.0025 - yaw).abs() < 1e-5);
    ensure!((el - dy * 0.0025 - pitch).abs() < 1e-5);
    *last = Some([yaw.rem_euclid(tau), pitch.clamp(-1.45, 1.45)]);
    Ok(
        json!({"virtual":"motion","dx":row["dx"],"dy":row["dy"],"point":row["point"],
        "eye":row["eye"],"yaw":row["yaw"],"pitch":row["pitch"]}),
    )
}

/// A closed panel may block the next layout. Hover on the first interactive frame.
pub(super) fn available(f: &Value, blocked: bool) -> Result<bool> {
    let l = &f["layout"];
    ensure!(l["panel"] == "None" && l["consumes"] == blocked);
    ensure!(f["capture"] == "Free" && f["after_capture"] == "Free");
    ensure!(f["after_panel"] == "None" && f["readback"] == false);
    if blocked {
        return Ok(false);
    }
    ensure!(f["after_consumes"] == false);
    center(l, "视角")?;
    Ok(true)
}
