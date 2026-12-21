//! Follow the expected sequence, allowing asynchronous waits without skipping input.
use super::*;
use ledger::{Book, JOBS, PLAN};

pub(super) struct Review<'a> {
    pub log: stream::Stream<'a>,
    pub state: frame::State,
    pub f: Value,
    pub job: usize,
    pub site: usize,
    pub view: Option<[f64; 2]>,
    book: Book,
    shots: Value,
    stops: Vec<Value>,
    clock: [u64; 2],
    request: u64,
    last: Value,
    stopped: Option<Value>,
}

fn partial(c: &Value) -> Option<u64> {
    let a = &c["active"];
    let id = a[0].as_u64()?;
    let remaining = a[4].as_u64()?;
    (c["event"] == "Started" && remaining > 0 && remaining < a[3].as_u64()?).then_some(id)
}

#[test]
fn opening_snapshot_does_not_require_a_full_duration_frame() {
    let row = |id, n| json!({"event":"Started","active":[id,"exa:utility_tank",null,180,n]});
    assert_eq!(partial(&Value::Null), None);
    assert_eq!(partial(&row(1, 180)), None);
    assert_eq!(partial(&row(1, 179)), Some(1));
    assert_eq!(partial(&row(2, 173)), Some(2));
    assert_eq!(partial(&row(2, 0)), None);
}

impl Review<'_> {
    pub fn present(&mut self, stage: &str, action: &str, shot: Option<&str>) -> Result<()> {
        let f = self.log.present(stage, shot)?;
        if stage != "Progress" {
            ensure!(f["after_pending"].is_null());
        }
        let panel = match action {
            "StartSurvival" | "Disconnect" => Some("Busy"),
            "RequestExit" => Some("None"),
            _ if stage == "Craft" => Some("Inventory"),
            _ if stage == "OpenCraft" => Some("Craft"),
            _ if stage == "CloseCraft" => Some("None"),
            _ if stage == "Survival" && self.state.panel == "Home" => Some("SinglePlayer"),
            _ => None,
        };
        self.state
            .check::<false>(&f, action, panel, self.stops.len())
            .with_context(|| format!("present {} {stage}", self.log.frames))?;
        ensure!(f["job"] == self.job && f["site"] == self.site && f["stops"] == self.stops.len());
        let a = &f["authority"];
        if a.is_object() {
            ensure!(f["flow"] == "World" && a["life"] == 1 && number(a, "player")? > 0);
            let clock = [number(a, "tick")?, number(a, "ack")?];
            ensure!(clock[0] >= self.clock[0] && clock[1] >= self.clock[1]);
            self.clock = clock;
            let reopened = !self.stops.is_empty();
            let craft = &a["craft"];
            let first = partial(craft).is_some_and(|id| partial(&self.last["craft"]) != Some(id));
            self.book
                .audit(a, reopened, shot.is_some() || first)
                .with_context(|| format!("ledger at present {} {stage}", self.log.frames))?;
            if !reopened {
                let completed = self.job
                    - usize::from(matches!(
                        stage,
                        "JobTab" | "Recipe" | "Toolbox" | "Prepare" | "Start" | "Progress"
                    ));
                let placed = self.site
                    - usize::from(matches!(
                        stage,
                        "Walk" | "Select" | "Aim" | "Preview" | "Placed"
                    ));
                let base = completed + placed;
                let devices = number(a, "count")? as usize;
                ensure!((placed..=placed + usize::from(stage == "Placed")).contains(&devices));
                let max = base + usize::from(matches!(stage, "Progress" | "Placed"));
                ensure!((base..=max).contains(&(number(a, "inventory")? as usize)));
            }
            if let Some(view) = self.view {
                input::camera(a, view)?;
            }
            if self.last.is_null() {
                let p = if reopened { [30.5, 34.5] } else { [30.5, 43.5] };
                input::settled(a, p)?;
                if let Some(old) = &self.stopped {
                    ensure!(old["slot"] == a["slot"] && old["player"] == a["player"]);
                    let pos = |v: &Value| serde_json::from_value::<[f64; 3]>(v["position"].clone());
                    ensure!(pos(a)?
                        .into_iter()
                        .zip(pos(old)?)
                        .all(|(x, y)| (x - y).abs() < 0.01));
                }
                ensure!(number(craft, "request")? == 0 && craft["pending"].is_null());
            }
            if stage != "Progress" {
                ensure!(craft["pending"].is_null() && craft["active"].is_null());
            }
            if stage == "Preview" {
                visual::preview(&f, self.site)?;
            } else {
                ensure!(a["preview"].is_null());
            }
            self.last = a.clone();
        } else {
            ensure!(f["flow"] != "World" || stage == "Enter" && self.last.is_null());
        }
        if let Some(name) = shot {
            ensure!(
                frame::ready(&self.f) && self.f["stage"] == stage && self.f["readback"] == false
            );
            visual::checkpoint(&self.f)?;
            visual::checkpoint(&f)?;
            self.shots[name] = f.clone();
        }
        self.f = f;
        Ok(())
    }

    pub fn show(&mut self, stage: &str) -> Result<()> {
        self.present(stage, "None", None)
    }

    fn shot(&mut self, stage: &str, index: usize) -> Result<()> {
        self.present(stage, "None", Some(SHOTS[index]))
    }

    fn enter(&mut self) -> Result<()> {
        self.show("Single")?;
        self.click("Single", "单人游戏")?;
        self.show("Survival")?;
        self.click("Survival", "生存世界")?;
        self.present("Enter", "StartSurvival", None)?;
        loop {
            self.show("Enter")?;
            if frame::ready(&self.f) && self.f["drawing"]["devices"] == self.last["count"] {
                break;
            }
        }
        self.show("Capture")?;
        self.click("Capture", "视角")?;
        // The following present consumes the release and cannot issue another input.
        self.show(if self.stops.is_empty() {
            "Inventory"
        } else {
            "Reopened"
        })
    }

    fn stop(&mut self) -> Result<()> {
        self.show("Pause")?;
        self.stopped = Some(self.last.clone());
        self.key("Escape", "Pause")?;
        self.show("Home")?;
        self.click("Home", "返回主菜单")?;
        self.present("Stop", "Disconnect", None)?;
        loop {
            self.show("Stop")?;
            if self.f["flow"] == "Home" {
                break;
            }
        }
        ensure!(self.f["identity_same"] == true && self.f["lock_released"] == true);
        ensure!((1..1 << 20).contains(&number(&self.f, "manifest_bytes")?));
        self.stops
            .push(json!({"present":self.log.frames,"manifest_bytes":self.f["manifest_bytes"]}));
        self.clock[1] = 0;
        self.view = None;
        self.last = Value::Null;
        Ok(())
    }

    fn workshop(&mut self) -> Result<()> {
        self.show("Inventory")?;
        self.key("Tab", "None")?;
        self.show("Craft")?;
        self.key("C", "Inventory")?;
        self.show("OpenCraft")?;
        for (i, &(recipe, ticks, _, _)) in JOBS.iter().enumerate() {
            self.job = i + 1;
            self.show("JobTab")?;
            self.click("JobTab", "tab")?;
            self.show("Recipe")?;
            self.click("Recipe", "recipe")?;
            let target = (i == 4).then_some(13);
            if target.is_some() {
                self.show("Toolbox")?;
                self.click("Toolbox", "toolbox")?;
            }
            self.show("Prepare")?;
            self.click("Prepare", "prepare")?;
            self.present("Start", "Craft", None)?;
            loop {
                self.show("Start")?;
                if visual::has_hud(&self.f, visual::PREPARED)? {
                    break;
                }
            }
            let id = format!("exa:{recipe}");
            ensure!(self.last["craft"]["selection"] == json!([id, target]));
            visual::hud(&self.f, visual::PREPARED)?;
            if i == 4 {
                self.shot("Start", 0)?;
            }
            self.click("Start", "start")?;
            self.present("Progress", "Craft", None)?;
            let request = number(&self.f, "after_pending")?;
            ensure!(request > self.request);
            self.request = request;
            let mut left = ticks;
            let mut progressed = false;
            loop {
                self.show("Progress")?;
                let c = &self.last["craft"];
                if c["pending"] == request {
                    ensure!(!progressed && self.last["inventory"] == i);
                    continue;
                }
                ensure!(
                    c["request"] == request && c["result"] == request && c["pending"].is_null()
                );
                if c["event"] == "Completed" {
                    ensure!(progressed && c["active"].is_null());
                    if self.last["inventory"] == i + 1 {
                        break;
                    }
                    continue;
                }
                ensure!(c["event"] == "Started" && self.last["inventory"] == i);
                let n = c["active"][4]
                    .as_u64()
                    .context("missing remaining crafting ticks")?;
                ensure!((1..=left).contains(&n));
                ensure!(c["active"] == json!([request, id, target, ticks, n]));
                left = n;
                if !progressed
                    && n < ticks
                    && visual::has_hud(&self.f, &format!("行动 #{request}　"))?
                {
                    visual::hud(&self.f, &format!("行动 #{request}　"))?;
                    progressed = true;
                    if let Some(k) = [6, 13, 15].iter().position(|&j| j == self.job) {
                        self.shot("Progress", k + 1)?;
                        ensure!(
                            self.last["craft"]["event"] == "Started" && self.last["inventory"] == i
                        );
                    }
                }
            }
        }
        self.show("Close")?;
        self.key("Tab", "Craft")?;
        self.show("CloseCraft")?;
        self.show("Recapture")?;
        self.click("Recapture", "视角")?;
        self.site = 1;
        self.show("Walk")
    }

    fn overview(&mut self, stage: &str, goal: Option<[f64; 2]>, index: usize) -> Result<()> {
        self.show(stage)?;
        if let Some(goal) = goal {
            self.walk(stage, goal)?;
        }
        self.aim(visual::overview_target(stage).map(|x| x as f32))?;
        loop {
            self.show(stage)?;
            if frame::ready(&self.f) && visual::meters_ready(&self.f)? {
                break;
            }
        }
        self.shot(stage, index)
    }

    fn build(&mut self) -> Result<()> {
        for (i, &(x, z, slot, _, _)) in PLAN.iter().enumerate() {
            self.site = i + 1;
            self.show("Walk")?;
            if i == 5 {
                self.walk("Walk", [35.5, 43.5])?;
                self.walk("Walk", [35.5, 36.5])?;
            }
            let goal = [x as f64 + 0.5, z as f64 + if i < 5 { 3.5 } else { -2.5 }];
            self.walk("Walk", goal)?;
            self.show("Select")?;
            self.key(&format!("Digit({})", slot + 1), "None")?;
            loop {
                self.show("Select")?;
                if self.last["slot"] == slot && frame::ready(&self.f) {
                    break;
                }
            }
            self.show("Aim")?;
            ensure!(self.last["slot"] == slot && frame::ready(&self.f));
            self.aim([x as f32 + 0.5, 48., z as f32 + 0.5])?;
            self.show("Preview")?;
            input::settled(&self.last, goal)?;
            if let Some((_, k)) = [(2, 4), (6, 6), (8, 7), (11, 8), (15, 9)]
                .into_iter()
                .find(|p| p.0 == self.site)
            {
                self.shot("Preview", k)?;
            }
            self.event(
                json!({"virtual":"right","edges":["down","up"]}),
                "None",
                "Captured",
            )?;
            let mut accepted = None;
            loop {
                self.show("Placed")?;
                if self.last["count"] == self.site && self.last["inventory"] == 15 + self.site {
                    let first = *accepted.get_or_insert(self.clock[0]);
                    if self.clock[0] - first >= 7
                        && frame::ready(&self.f)
                        && self.f["drawing"]["devices"] == self.site
                    {
                        break;
                    }
                }
            }
            if i == 4 {
                self.overview("TankLine", None, 5)?;
            }
        }
        self.overview("Wired", None, 10)?;
        self.overview("Front", Some([30.5, 31.75]), 11)?;
        self.overview("East", Some([34.5, 33.5]), 12)?;
        self.overview("Shutdown", Some([30.5, 34.5]), 13)
    }
}

pub(super) fn timeline(events: &[u8], result: &Value, report: &Value) -> Result<Value> {
    let mut r = Review {
        log: stream::Stream::new(events)?,
        state: frame::State::default(),
        f: Value::Null,
        job: 0,
        site: 0,
        view: None,
        book: Book::default(),
        shots: json!({}),
        stops: Vec::new(),
        clock: [0; 2],
        request: 0,
        last: Value::Null,
        stopped: None,
    };
    let gpu = r.log.startup(report)?;
    r.show("Focus")?;
    r.event(json!({"virtual":"focus"}), "Home", "Free")?;
    r.enter()?;
    r.workshop()?;
    r.build()?;
    r.stop()?;
    r.enter()?;
    r.overview("Reopened", None, 14)?;
    r.stop()?;
    r.show("Exit")?;
    r.click("Exit", "退出游戏")?;
    r.present("Done", "RequestExit", None)?;
    let mut summary = r.log.finish(result, &report["desktop"], &r.stops)?;
    summary["shots"] = r.shots;
    summary["stops"] = json!(r.stops);
    summary["gpu"] = gpu;
    summary["hammer_sha256"] = json!(r.book.hammer);
    Ok(summary)
}
