//! Reconstruct inputs from the previous present. Release at the same physical pointer position.
use super::*;
use route::Review;

pub(super) fn camera(a: &Value, [yaw, pitch]: [f64; 2]) -> Result<()> {
    let d = a["yaw"].as_f64().context("missing yaw")? - yaw;
    ensure!(d.sin().atan2(d.cos()).abs() < 1e-5);
    ensure!((a["pitch"].as_f64().context("missing pitch")? - pitch).abs() < 1e-5);
    Ok(())
}

pub(super) fn settled(a: &Value, [x, z]: [f64; 2]) -> Result<()> {
    ensure!(a["moving"] == false);
    for key in ["position", "body", "eye"] {
        let [u, v, w] = serde_json::from_value::<[f64; 3]>(a[key].clone())?;
        ensure!(
            (u - x).hypot(w - z) <= 0.09
                && (v - if key == "eye" { 49.58 } else { 48. }).abs() < 0.01
        );
    }
    Ok(())
}

fn centre(hit: &Value, target: &str, job: usize) -> Result<[f64; 2]> {
    if target == "视角" {
        return Ok([640., 400.]);
    }
    let [x, y, u, v] = visual::label(hit)?;
    let text = hit["text"].as_str().context("missing target label")?;
    let dismantle = job == 5;
    let expected = match target {
        "tab" => {
            if dismantle {
                "拆解  "
            } else {
                "制作  "
            }
        }
        "recipe" => [
            "木板 ×4",
            "木板 ×4",
            "木板 ×4",
            "石锤 ×1（新工具）",
            "拆解 工具箱 ×1",
            "储罐 ×1",
            "储罐 ×1",
            "管道 ×8",
            "阀门 ×1",
            "电缆 ×12",
            "电缆 ×12",
            "泵 ×1",
            "燃料发电机 ×1",
            "取水机 ×1",
            "净水器 ×1",
        ][job - 1],
        "toolbox" => "背包 5　工具箱 ×1",
        "prepare" => {
            if dismantle {
                "准备拆解"
            } else {
                "准备制作"
            }
        }
        "start" => {
            if dismantle {
                "开始拆解"
            } else {
                "开始制作"
            }
        }
        _ => target,
    };
    ensure!(text.starts_with(expected));
    ensure!(
        target != "recipe" || text.ends_with("  ·  可准备"),
        "Recipe is not ready to prepare"
    );
    Ok([(x + u) * 0.5, (y + v) * 0.5])
}

impl Review<'_> {
    pub fn event(
        &mut self,
        mut e: Value,
        panel: &'static str,
        capture: &'static str,
    ) -> Result<()> {
        let row = self.log.peek()?;
        ensure!(
            row["virtual"] == e["virtual"] && row["virtual"].is_string(),
            "unexpected input after present {}",
            self.log.frames
        );
        let scope = frame::scope(&row["scope"])?;
        let releases_view = self.state.capture == "Captured" && capture == "Free";
        if self.state.panel == panel && !releases_view {
            ensure!(scope == self.state.scope);
        } else {
            ensure!(scope > self.state.scope);
        }
        self.state.panel = panel;
        self.state.capture = capture;
        self.state.scope = scope;
        e["scope"] = row["scope"].clone();
        e["panel"] = json!(panel);
        e["capture"] = json!(capture);
        self.log.batch(e)
    }

    pub fn key(&mut self, key: &str, panel: &'static str) -> Result<()> {
        let used = self.state.panel != "None";
        let capture = if key.starts_with("Digit(") {
            "Captured"
        } else {
            "Free"
        };
        self.event(
            json!({"virtual":"key","key":key,"edges":["down","up"],"ui_consumed":used}),
            panel,
            capture,
        )
    }

    pub fn click(&mut self, stage: &str, target: &str) -> Result<()> {
        let panel = self.state.panel;
        ensure!(self.state.capture == "Free");
        let mut scrolled = false;
        let mut earliest = 0;
        let mut stable = 0;
        let mut last = Value::Null;
        let mut hover = None;
        loop {
            // Measure from the triggering present, before the batch is logged.
            let presented = self.log.us;
            let row = self.log.peek()?;
            let hit = &self.f["layout"]["hit"];
            let center = centre(hit, target, self.job);
            if center.is_ok() && self.log.us >= earliest {
                stable = if *hit == last { stable + 1 } else { 1 };
                last = hit.clone();
            } else {
                stable = 0;
            }
            if row.get("present").is_some() {
                self.show(stage)?;
                continue;
            }
            ensure!(self.log.us >= earliest);
            match row["virtual"].as_str() {
                Some("scroll") => {
                    ensure!(
                        hover.is_none()
                            && matches!(target, "recipe" | "prepare" | "start" | "toolbox")
                    );
                    let x = if target == "recipe" { 300 } else { 840 };
                    ensure!(row["dy"].as_f64() == Some(-160.));
                    let point = serde_json::from_value::<[f64; 2]>(row["pixel"].clone())?;
                    ensure!(point == [x as f64, 400.]);
                    self.event(
                        json!({"virtual":"scroll","pixel":row["pixel"],"dy":row["dy"]}),
                        panel,
                        "Free",
                    )?;
                    earliest = presented + 500_000;
                    scrolled = true;
                    stable = 0;
                    last = Value::Null;
                }
                Some("hover" | "left-down") => {
                    let point = serde_json::from_value::<[f64; 2]>(row["pixel"].clone())?;
                    ensure!(point
                        .into_iter()
                        .zip(center?)
                        .all(|(a, b)| (a - b).abs() < 0.0002));
                    if row["virtual"] == "hover" {
                        ensure!(hover.is_none());
                        hover = Some((point, hit.clone()));
                        self.event(
                            json!({"virtual":"hover","target":target,"pixel":row["pixel"]}),
                            panel,
                            "Free",
                        )?;
                    } else {
                        let (previous, layout) = hover.context("missing hover")?;
                        ensure!(
                            previous == point
                                && layout == *hit
                                && stable >= if scrolled { 13 } else { 2 }
                        );
                        let used = target != "视角";
                        let capture = if used { "Free" } else { "Captured" };
                        self.event(
                            json!({"virtual":"left-down","target":target,"pixel":row["pixel"],
                            "ui_consumed":used,"handled":used}),
                            panel,
                            capture,
                        )?;
                        self.show(stage)?;
                        ensure!(layout == self.f["layout"]["hit"]);
                        return self.event(
                            json!({"virtual":"left-up","target":target}),
                            panel,
                            capture,
                        );
                    }
                }
                _ => anyhow::bail!("invalid click sequence at {stage}"),
            }
            self.show(stage)?;
        }
    }

    fn motion(&mut self, row: &Value, yaw: f64, pitch: f64) -> Result<()> {
        let a = &self.f["authority"];
        let dx = row["dx"].as_f64().context("missing horizontal delta")?;
        let dy = row["dy"].as_f64().context("missing vertical delta")?;
        camera(a, [yaw - dx * 0.0025, pitch + dy * 0.0025])?;
        self.view = Some([yaw, pitch]);
        Ok(())
    }

    pub fn aim(&mut self, point: [f32; 3]) -> Result<()> {
        let row = self.log.peek()?;
        let a = &self.f["authority"];
        ensure!(serde_json::from_value::<[f32; 3]>(row["point"].clone())? == point);
        ensure!(row["eye"] == a["eye"] && row["yaw"] == a["yaw"] && row["pitch"] == a["pitch"]);
        let eye = serde_json::from_value::<[f64; 3]>(a["eye"].clone())?;
        let [x, y, z] = std::array::from_fn(|i| f64::from(point[i]) - eye[i]);
        self.motion(&row, x.atan2(-z), y.atan2(x.hypot(z)))?;
        self.event(
            json!({"virtual":"motion","point":row["point"],"eye":row["eye"],
            "yaw":row["yaw"],"pitch":row["pitch"],"dx":row["dx"],"dy":row["dy"]}),
            "None",
            "Captured",
        )
    }

    pub fn walk(&mut self, stage: &str, goal: [f64; 2]) -> Result<()> {
        let mut held = false;
        let mut moved = false;
        let start = self.log.us;
        loop {
            ensure!(self.log.us - start < 12_000_000);
            let a = &self.f["authority"];
            let [x, y, z] = serde_json::from_value::<[f64; 3]>(a["body"].clone())?;
            ensure!((y - 48.).abs() < 0.01);
            if moved && !held && settled(a, goal).is_ok() && frame::ready(&self.f) {
                return Ok(());
            }
            let row = self.log.peek()?;
            if row.get("present").is_none() {
                ensure!(serde_json::from_value::<[f64; 2]>(row["goal"].clone())? == goal);
                let (dx, dz) = (goal[0] - x, goal[1] - z);
                let advance = dx.hypot(dz) > 0.09;
                let edge = match (held, advance) {
                    (false, true) => "down",
                    (true, true) => "hold",
                    (true, false) => "up",
                    _ => anyhow::bail!("duplicate forward release"),
                };
                if advance {
                    self.motion(&row, dx.atan2(-dz), -0.2)?;
                } else {
                    ensure!(row["dx"].as_f64() == Some(0.) && row["dy"].as_f64() == Some(0.));
                }
                self.event(
                    json!({"virtual":"walk","goal":row["goal"],"edge":edge,
                    "dx":row["dx"],"dy":row["dy"]}),
                    "None",
                    "Captured",
                )?;
                moved = true;
                held = advance;
            }
            self.show(stage)?;
        }
    }
}
