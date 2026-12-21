//! Derive the next allowed input from the last layout, view and authoritative state.
use super::*;
use trace::Step::*;

pub(super) fn preview(f: &Value) -> Result<()> {
    let a = &f["authority"];
    ensure!(a["slot"] == 6 && a["inventory"] == 3 && a["target"].is_null());
    ensure!(
        a["ghost"] == json!([[30, 48, 38], 19, true])
            && f["drawing"]["calls"][1].as_u64().is_some_and(|v| v > 0)
    );
    let hint = "相邻电缆 2 段，同网可见 1 台发电机，开启且有燃料 1 台";
    ensure!(
        visible(&f["layout"]["hud"], hint)?,
        "Missing cable network hint"
    );
    Ok(())
}

pub(super) fn visible(labels: &Value, text: &str) -> Result<bool> {
    for label in labels.as_array().context("Missing layout rows")? {
        if label["text"].as_str().is_some_and(|s| s.contains(text)) {
            bounds::label(label)?;
            return Ok(true);
        }
    }
    Ok(false)
}

// Mouse deltas use atan2 in [-pi, pi] minus the unmodified camera yaw in [0, tau).
fn check_delta(before: f64, target: f64, dx: f64) -> Result<()> {
    ensure!((0.0..std::f64::consts::TAU).contains(&before));
    ensure!(
        (target - before - dx * 0.0025).abs() < 1e-5,
        "Unexpected horizontal turn"
    );
    Ok(())
}

#[test]
fn raw_turn_can_cross_the_yaw_seam_but_cannot_gain_a_full_revolution() -> Result<()> {
    let yaw = 4.710045337677;
    let goal = (-0.0878753662109_f64).atan2(-2.0002059936523);
    let delta = -3123.09322357178;
    check_delta(yaw, goal, delta)?;
    ensure!(check_delta(yaw, goal, delta + std::f64::consts::TAU / 0.0025).is_err());
    Ok(())
}

impl Review<'_> {
    pub fn event(
        &mut self,
        mut e: Value,
        panel: &'static str,
        capture: &'static str,
    ) -> Result<()> {
        let row = self.log.peek()?;
        let scope = frame::scope(&row["scope"])?;
        if self.state.panel != panel || self.state.capture == "Captured" && capture == "Free" {
            ensure!(scope > self.state.scope);
        } else {
            ensure!(scope == self.state.scope);
        }
        self.state.scope = scope;
        self.state.panel = panel;
        self.state.capture = capture;
        e["panel"] = json!(panel);
        e["capture"] = json!(capture);
        e["scope"] = row["scope"].clone();
        self.log.batch(e)
    }

    pub fn key(&mut self, key: &str, panel: &'static str, capture: &'static str) -> Result<()> {
        self.event(json!({"virtual":"key","key":key,"edges":["down","up"],"ui_consumed":self.state.panel!="None"}),panel,capture)
    }

    fn page(&mut self, pages: &mut usize) -> Result<()> {
        ensure!(*pages < 4 && self.state.panel == "Inspection");
        let start = self.log.us;
        *pages += 1;
        self.key(
            if *pages % 2 == 1 {
                "PageDown"
            } else {
                "PageUp"
            },
            "Inspection",
            "Free",
        )?;
        loop {
            self.more()?;
            if self.log.us - start >= 900000 {
                break;
            }
        }
        Ok(())
    }
    pub fn verify_label(&mut self, label: &str) -> Result<()> {
        ensure!(self.state.panel == "Inspection" && self.state.capture == "Free");
        let mut pages = 0;
        while !visible(&self.f["visible"], label)? {
            ensure!(self.f["layout"]["hit"].is_null());
            self.page(&mut pages)?;
        }
        Ok(())
    }

    pub fn click(
        &mut self,
        target: &str,
        panel: &'static str,
        action: &str,
        after: &'static str,
    ) -> Result<()> {
        let used = panel != "None";
        let mut pages = 0;
        let mut last = None;
        let mut stable = 0;
        let capture = if used { "Free" } else { "Captured" };
        loop {
            ensure!(self.state.panel == panel && self.state.capture == "Free");
            let h = &self.f["layout"]["hit"];
            let center = if !used {
                if self.f["ready"] != true
                    || self.f["consumes"] != false
                    || self.f["after_consumes"] != false
                    || !visible(&self.f["layout"]["hud"], "左键开始控制视角")?
                {
                    self.more()?;
                    continue;
                }
                [640., 400.]
            } else if h.is_null() {
                self.page(&mut pages)?;
                last = None;
                continue;
            } else {
                ensure!(
                    h["text"].as_str().is_some_and(|s| s.starts_with(target)),
                    "Wrong button label"
                );
                let [x, y, r, b] = bounds::label(h)?;
                [(x + r) / 2., (y + b) / 2.]
            };
            if last.as_ref() != Some(h) {
                let row = self.log.peek()?;
                let xy = serde_json::from_value::<[f64; 2]>(row["pixel"].clone())?;
                ensure!(xy
                    .into_iter()
                    .zip(center)
                    .all(|(a, b)| (a - b).abs() < 0.0002));
                last = Some(h.clone());
                self.event(
                    json!({"virtual":"hover","target":target,"pixel":row["pixel"]}),
                    panel,
                    "Free",
                )?;
                stable = 0;
            } else {
                stable += 1;
                if panel != "Inspection" || stable >= 12 {
                    let pixel = &self.log.peek()?["pixel"];
                    ensure!(serde_json::from_value::<[f64; 2]>(pixel.clone())?
                        .into_iter()
                        .zip(center)
                        .all(|(a, b)| (a - b).abs() < 0.0002));
                    self.event(json!({"virtual":"left-down","target":target,"pixel":pixel,"ui_consumed":used,"handled":used}),panel,capture)?;
                    break;
                }
            }
            self.more()?;
        }
        self.more()?;
        ensure!(last.as_ref() == Some(&self.f["layout"]["hit"]));
        self.event(json!({"virtual":"left-up","target":target}), panel, capture)?;
        let previous = self.f["authority"]["inspection"].clone();
        self.show(action, Some(after), None)?;
        if let Submit(id, ..) | Control(id, _) = self.step {
            ensure!(previous[0] == id);
            let revision = previous[1].as_u64().context("Missing previous revision")?;
            let mut start = None;
            loop {
                self.more()?;
                let a = &self.f["authority"];
                let tick = number(a, "tick")?;
                ensure!(a["inspection"][0] == id);
                let d = &a["devices"][id.to_string()];
                let done = match self.step {
                    Submit(_, _, n) => a["status"] == json!([id, n, true]),
                    Control(2, true) => d[1] == true && d[3] == false,
                    Control(3, on) => d[2].as_f64() == Some(if on { 1. } else { 0. }),
                    _ => false,
                };
                if done && a["inspection"][1].as_u64().is_some_and(|v| v > revision) {
                    if tick >= *start.get_or_insert(tick) + 7 {
                        break;
                    }
                } else {
                    ensure!(start.is_none());
                }
            }
        }
        Ok(())
    }

    fn motion(&mut self, row: &Value, yaw: f64, pitch: f64) -> Result<()> {
        let dx = row["dx"].as_f64().context("Missing yaw delta")?;
        let dy = row["dy"].as_f64().context("Missing pitch delta")?;
        check_delta(
            self.f["authority"]["yaw"].as_f64().context("Missing yaw")?,
            yaw,
            dx,
        )?;
        motion::camera(
            &self.f["authority"],
            [yaw - dx * 0.0025, pitch + dy * 0.0025],
        )?;
        self.view = Some([yaw, pitch]);
        Ok(())
    }

    pub fn walk(&mut self, goal: [f64; 2]) -> Result<()> {
        let start = self.log.us;
        let mut held = false;
        loop {
            self.active()?;
            ensure!(self.log.us - start < 12_000_000);
            let a = &self.f["authority"];
            let [x, y, z] = serde_json::from_value::<[f64; 3]>(a["body"].clone())?;
            ensure!((y - 48.).abs() < 0.01);
            let (dx, dz) = (goal[0] - x, goal[1] - z);
            let yaw = dx.atan2(-dz);
            let moving = dx.hypot(dz) > 0.09;
            if !moving && !held {
                if self.f["ready"] == true && motion::settled(a, goal).is_ok() {
                    return Ok(());
                }
            } else if !held
                || !moving
                || (yaw - a["yaw"].as_f64().context("Missing camera yaw")?).abs() >= 0.001
            {
                let e = self.log.peek()?;
                let edge = if !held {
                    "down"
                } else if moving {
                    "hold"
                } else {
                    "up"
                };
                ensure!(serde_json::from_value::<[f64; 2]>(e["goal"].clone())? == goal);
                if moving {
                    self.motion(&e, yaw, -0.2)?;
                } else {
                    ensure!(e["dx"] == 0 && e["dy"] == 0);
                }
                self.event(json!({"virtual":"walk","goal":e["goal"],"edge":edge,"dx":e["dx"],"dy":e["dy"]}),"None","Captured")?;
                held = moving;
            }
            self.more()?;
        }
    }

    pub fn aim(&mut self, point: [f32; 3]) -> Result<()> {
        self.active()?;
        let e = self.log.peek()?;
        let a = &self.f["authority"];
        ensure!(serde_json::from_value::<[f32; 3]>(e["point"].clone())? == point);
        ensure!(e["eye"] == a["eye"] && e["yaw"] == a["yaw"] && e["pitch"] == a["pitch"]);
        let eye = serde_json::from_value::<[f64; 3]>(a["eye"].clone())?;
        let [x, y, z] = std::array::from_fn(|i| f64::from(point[i]) - eye[i]);
        self.motion(&e, x.atan2(-z), y.atan2(x.hypot(z)))?;
        self.event(json!({"virtual":"motion","point":e["point"],"eye":e["eye"],"yaw":e["yaw"],"pitch":e["pitch"],"dx":e["dx"],"dy":e["dy"]}),"None","Captured")?;
        self.more()?;
        self.active()
    }

    pub fn change(&mut self) -> Result<()> {
        self.active()?;
        let a = &self.f["authority"];
        let rev = number(a, "geometry")?;
        let (event, inventory, id) = match self.step {
            Remove(id) => {
                ensure!(a["target"] == id);
                if id == 15 {
                    ensure!(a["protected"] == false && a["devices"]["15"][1] == false);
                } else {
                    ensure!(a["balance"][2].as_u64().is_some_and(|s| s < 64));
                }
                ("remove", if id == 15 { 4 } else { 3 }, id)
            }
            Connect => {
                preview(&self.f)?;
                ("right", 4, 16)
            }
            _ => anyhow::bail!("Unexpected edit"),
        };
        self.event(
            json!({"virtual":event,"edges":["down","up"]}),
            "None",
            "Captured",
        )?;
        loop {
            self.more()?;
            self.active()?;
            let a = &self.f["authority"];
            if id == 15 {
                ensure!(number(a, "geometry")? == rev && a["inventory"] == 4);
                if a["protected"] == true {
                    break;
                }
            } else if self.f["ready"] == true
                && a["inventory"] == inventory
                && a["faces"].get("12").is_none()
                && (id != 12 || ledger::off(a))
            {
                ensure!(number(a, "geometry")? > rev);
                ensure!((id == 16) == (a["faces"]["16"] == 18));
                break;
            }
        }
        Ok(())
    }

    pub fn need(&mut self, k: &str, id: u64) -> Result<()> {
        self.active()?;
        let old = loop {
            let a = &self.f["authority"];
            ensure!(a["needs"][0] == id - 1 && a["needs"][3] == 0);
            let water = a["needs"][1].as_u64().context("Missing water level")?;
            if k != "U" || water < 9990 {
                ensure!(k != "U" || a["slot"] == 0);
                ensure!(k != "H" || a["pond"] == true);
                break water;
            }
            self.more()?;
            self.active()?;
        };
        self.key(k, "None", "Captured")?;
        for (action, blocked) in [("Items", true), ("None", false)] {
            self.show(action, None, None)?;
            ensure!(self.f["consumes"] == true && self.f["after_consumes"] == blocked);
            let req = &self.f["authority"]["needs"][0];
            ensure!(req == id - 1 || req == id);
        }
        loop {
            self.more()?;
            self.active()?;
            let n = &self.f["authority"]["needs"];
            if n[0] == id {
                ensure!(id == 3 || n[1].as_u64().is_some_and(|v| v > old));
                return Ok(());
            }
            ensure!(n[0] == id - 1);
        }
    }
}
