//! Reconstruct the route from successive presents, without consulting the driver's decisions.
use super::*;
use Step::*;

#[derive(Clone, Copy)]
pub(super) enum Step {
    Focus,
    Single,
    Survival,
    Enter,
    Capture,
    Close,
    Pause,
    Home,
    Stop,
    Exit,
    Walk([f64; 2]),
    Select(u8),
    Aim(usize),
    Inspect(u64),
    Adjust(&'static str),
    Submit(u64, &'static str, u64),
    Control(u64, bool),
    Verify(&'static str),
    Remove(u64),
    Rewire,
    Connect,
    DrinkTarget,
    Need(&'static str, u64),
    Mark(&'static str),
    Photo(usize),
}
const NORTH: [f64; 2] = [30.5, 34.5];
const EAST: [f64; 2] = [35.5, 34.5];
const SOUTH: [f64; 2] = [35.5, 43.5];
const VALVE: [f64; 2] = [30.5, 43.5];
const PUMP: [f64; 2] = [29.5, 43.5];
const MAIN: [f64; 2] = [30.5, 41.5];
const INTAKE: [f64; 2] = [27.5, 34.5];
const PURIFIER: [f64; 2] = [32.5, 34.5];
const POND: [f64; 2] = [25.5, 34.5];

const EXPECTED: [Step; 179] = [
    Focus,
    Single,
    Survival,
    Enter,
    Mark("initial"),
    Capture,
    Walk(NORTH),
    Aim(15),
    Inspect(15),
    Adjust("第 10 格 ·"),
    Submit(15, "装入第 10 格", 1),
    Mark("load-slot-9"),
    Adjust("第 15 格 ·"),
    Submit(15, "装入第 15 格", 2),
    Mark("load-slot-14"),
    Submit(15, "启动", 3),
    Mark("no-load"),
    Photo(0),
    Submit(15, "停机", 4),
    Close,
    Capture,
    Walk(INTAKE),
    Walk([27.5, 36.5]),
    Aim(6),
    Inspect(6),
    Submit(6, "启动", 5),
    Verify("供电不足"),
    Mark("without-power-6"),
    Photo(1),
    Close,
    Capture,
    Walk(INTAKE),
    Walk(PURIFIER),
    Walk([32.5, 36.5]),
    Aim(8),
    Inspect(8),
    Submit(8, "启动", 6),
    Verify("原水不足"),
    Mark("without-power-8"),
    Photo(2),
    Close,
    Capture,
    Walk(PURIFIER),
    Mark("unpowered"),
    Walk(NORTH),
    Aim(15),
    Inspect(15),
    Submit(15, "启动", 7),
    Mark("powered"),
    Photo(3),
    Close,
    Capture,
    Walk(EAST),
    Walk(SOUTH),
    Walk(VALVE),
    Aim(3),
    Inspect(3),
    Control(3, false),
    Mark("control-3-false"),
    Close,
    Capture,
    Walk(PUMP),
    Aim(2),
    Inspect(2),
    Control(2, true),
    Mark("control-2-true"),
    Close,
    Capture,
    Walk(VALVE),
    Aim(3),
    Inspect(3),
    Mark("closed-valve"),
    Photo(4),
    Control(3, true),
    Mark("control-3-true"),
    Close,
    Capture,
    Walk(PUMP),
    Aim(2),
    Inspect(2),
    Mark("pumping"),
    Photo(5),
    Close,
    Capture,
    Walk(VALVE),
    Walk(MAIN),
    Aim(12),
    Photo(6),
    Remove(12),
    Mark("wire-cut"),
    Photo(7),
    Walk(VALVE),
    Walk(PUMP),
    Aim(2),
    Inspect(2),
    Verify("供电不足"),
    Mark("outage"),
    Photo(8),
    Close,
    Capture,
    Walk(VALVE),
    Walk(MAIN),
    Select(6),
    Rewire,
    Photo(9),
    Connect,
    Mark("restored"),
    Select(2),
    Aim(16),
    Photo(10),
    Walk(VALVE),
    Walk(SOUTH),
    Walk(EAST),
    Walk(NORTH),
    Aim(15),
    Inspect(15),
    Submit(15, "停机", 8),
    Mark("generator-off"),
    Photo(11),
    Close,
    Capture,
    Aim(15),
    Remove(15),
    Photo(12),
    Walk(PURIFIER),
    Walk([32.5, 36.5]),
    Aim(8),
    Inspect(8),
    Adjust("+10"),
    Adjust("单份"),
    Adjust("+10"),
    Verify("整批领取 11 份"),
    Photo(13),
    Submit(8, "整批领取 11 份", 9),
    Mark("collected"),
    Verify("上次本人请求 #9 已完成"),
    Photo(14),
    Close,
    Capture,
    Select(0),
    Need("U", 1),
    Mark("U"),
    Photo(15),
    Walk(PURIFIER),
    Walk(POND),
    Walk([25.5, 37.5]),
    DrinkTarget,
    Mark("pond"),
    Photo(16),
    Need("H", 2),
    Mark("H"),
    Photo(17),
    Need("K", 3),
    Mark("K"),
    Photo(18),
    Walk(POND),
    Walk([26., 35.]),
    Select(1),
    Walk([34.5, 35.]),
    Walk(NORTH),
    Mark("before-restart"),
    Pause,
    Home,
    Stop,
    Single,
    Survival,
    Enter,
    Mark("reopened"),
    Capture,
    Aim(15),
    Inspect(15),
    Mark("final"),
    Photo(19),
    Close,
    Capture,
    Pause,
    Home,
    Stop,
    Exit,
];

impl Step {
    fn name(self) -> &'static str {
        match self {
            Focus => "Focus",
            Single => "Single",
            Survival => "Survival",
            Enter => "Enter",
            Capture => "Capture",
            Close => "Close",
            Pause => "Pause",
            Home => "Home",
            Stop => "Stop",
            Exit => "Exit",
            Walk(_) => "Walk",
            Select(_) => "Select",
            Aim(_) => "Aim",
            Inspect(_) => "Inspect",
            Adjust(_) => "Adjust",
            Submit(..) => "Submit",
            Control(..) => "Control",
            Verify(_) => "Verify",
            Remove(_) => "Remove",
            Rewire => "Rewire",
            Connect => "Connect",
            DrinkTarget => "DrinkTarget",
            Need(..) => "Need",
            Mark(_) => "Mark",
            Photo(_) => "Photo",
        }
    }
}

pub(super) struct Review<'a> {
    pub log: Stream<'a>,
    pub state: frame::State,
    pub f: Value,
    pub view: Option<[f64; 2]>,
    pub status: Value,
    pub step: Step,
    pub index: usize,
    clock: [u64; 2],
    stops: Vec<Value>,
    shots: Value,
}

impl Review<'_> {
    pub fn show(
        &mut self,
        action: &str,
        after: Option<&'static str>,
        png: Option<&str>,
    ) -> Result<()> {
        let f = self.log.present(self.step.name(), png)?;
        self.state
            .check::<true>(&f, action, after, self.stops.len())?;
        ensure!(f["index"] == self.index && f["stops"] == self.stops.len());
        let a = &f["authority"];
        if a.is_object() {
            let tick = number(a, "tick")?;
            let ack = number(a, "ack")?;
            ensure!(tick >= self.clock[0] && ack >= self.clock[1]);
            self.clock = [tick, ack];
            records::fields(a, &json!({"player":1,"life":1,"hp":100}))?;
            if let Some(view) = self.view {
                motion::camera(a, view)?;
            }
            let d = &f["drawing"];
            let n = a["faces"]
                .as_object()
                .context("Missing upload masks")?
                .len();
            let ready = frame::ready(&f)
                && matches!(n, 14 | 15)
                && d["devices"] == n
                && number(d, "solid_parts")? > 0
                && d["calls"][0].as_u64().is_some_and(|x| x > 0);
            ensure!(f["ready"] == ready);
            let previous = &self.status;
            let pending = previous.is_array() && previous[2].is_null();
            if pending && a["status"] != *previous {
                ensure!(a["status"] == json!([previous[0], previous[1], true]));
                self.status = a["status"].clone();
            }
            ensure!(a["status"] == self.status);
            if let (Submit(id, _, request), "Inspection") = (self.step, action) {
                ensure!(request == self.status[1].as_u64().unwrap_or(0) + 1 && !pending);
                self.status = json!([id, request, null]);
            }
            if action == "Disconnect" {
                ensure!(!pending);
                self.status = Value::Null;
            }
            ensure!(
                f["after_status"] == self.status,
                "Unexpected device request"
            );
            let detailed = matches!(self.step, Mark(_) | Photo(_));
            ensure!(a.get("facts").is_some() == detailed && a.get("slots").is_some() == detailed);
        } else {
            ensure!(f["ready"] == false && f["after_status"].is_null());
        }
        if let Mark(label) = self.step {
            ensure!(f["mark"] == label);
        } else {
            ensure!(f.get("mark").is_none());
        }
        ensure!(f.get("visible").is_some() == (png.is_some() || matches!(self.step, Verify(_))));
        self.f = f;
        Ok(())
    }

    pub fn more(&mut self) -> Result<()> {
        self.show("None", None, None)
    }
    pub fn active(&self) -> Result<()> {
        ensure!(
            self.state.panel == "None"
                && self.state.capture == "Captured"
                && self.f["consumes"] == false
        );
        Ok(())
    }

    fn run(&mut self, book: &mut ledger::Book<'_>) -> Result<()> {
        self.more()?;
        match self.step {
            Focus => self.event(json!({"virtual":"focus"}), "Home", "Free")?,
            Enter => {
                while self.f["ready"] != true {
                    self.more()?;
                }
                ensure!(
                    self.state.panel == "None"
                        && self.state.capture == "Free"
                        && self.f["drawing"]["devices"] == 15
                );
            }
            Single => self.click("单人游戏", "Home", "None", "SinglePlayer")?,
            Survival => self.click("生存世界", "SinglePlayer", "StartSurvival", "Busy")?,
            Home => self.click("返回主菜单", "Pause", "Disconnect", "Busy")?,
            Exit => self.click("退出游戏", "Home", "RequestExit", "None")?,
            Capture => self.click("视角", "None", "None", "None")?,
            Adjust(label) | Submit(_, label, _) => {
                self.click(label, "Inspection", "Inspection", "Inspection")?
            }
            Control(id, on) => self.click(
                match (id, on) {
                    (2, true) => "启动泵",
                    (3, true) => "全开",
                    _ => "全关",
                },
                "Inspection",
                "Inspection",
                "Inspection",
            )?,
            Verify(label) => self.verify_label(label)?,
            Walk(goal) => self.walk(goal)?,
            Aim(id) => {
                let (x, z, ..) = PLAN[if id == 16 { 11 } else { id - 1 }];
                self.aim([
                    x as f32 + 0.5,
                    if matches!(id, 6 | 8) { 48.65 } else { 48.5 },
                    z as f32 + 0.5,
                ])?;
                ensure!(self.f["authority"]["target"] == id);
            }
            Inspect(id) => {
                self.active()?;
                ensure!(self.f["authority"]["target"] == id);
                self.key("E", "Inspection", "Free")?;
                loop {
                    self.more()?;
                    let a = &self.f["authority"];
                    ensure!(a["target"] == id && a["inspection"][0] == id);
                    if self.log.peek()?["index"] != self.index {
                        break;
                    }
                }
            }
            Close => {
                ensure!(self.state.panel == "Inspection");
                self.key("Escape", "Inspection", "Free")?;
                self.show("Inspection", Some("None"), None)?;
                while self.f["layout"]["panel"] != "None"
                    || self.f["consumes"] == true
                    || self.f["after_consumes"] == true
                {
                    self.more()?;
                }
                ensure!(self.f["authority"]["inspection"].is_null());
            }
            Select(slot) => {
                self.active()?;
                self.key(&format!("Digit({})", slot + 1), "None", "Captured")?;
                loop {
                    self.more()?;
                    self.active()?;
                    if self.f["ready"] == true && self.f["authority"]["slot"] == slot {
                        break;
                    }
                }
            }
            Need(k, i) => self.need(k, i)?,
            DrinkTarget => {
                self.aim([25.5, 48., 39.5])?;
                while self.f["authority"]["pond"] != true {
                    self.more()?;
                    self.active()?;
                }
            }
            Rewire => {
                self.aim([30.5, 48., 38.5])?;
                input::preview(&self.f)?;
            }
            Connect | Remove(_) => self.change()?,
            Pause => {
                self.active()?;
                self.key("Escape", "Pause", "Free")?;
            }
            Stop => {
                while self.f["flow"] == "Stopping" {
                    self.more()?;
                }
                ensure!(
                    self.f["flow"] == "Home"
                        && self.f["identity_same"] == true
                        && self.f["lock_released"] == true
                );
                ensure!((1..1 << 20).contains(&number(&self.f, "manifest_bytes")?));
                self.stops.push(
                    json!({"manifest_bytes":self.f["manifest_bytes"],"present":self.log.frames}),
                );
                self.view = None;
                self.clock[1] = 0;
                self.status = Value::Null;
            }
            Mark(label) => self.mark(book, label)?,
            Photo(i) => {
                while self.f["ready"] != true {
                    self.more()?;
                }
                visual::scene(&self.f, i)?;
                let name = SHOTS[i];
                self.show("None", None, Some(name))?;
                visual::scene(&self.f, i)?;
                self.shots[name] = visual::shot(&self.f, i)?;
            }
        }
        Ok(())
    }
}

pub(super) fn replay(
    events: &[u8],
    rows: &[u8],
    result: &Value,
    report: &Value,
    origin: &Origin,
) -> Result<Value> {
    let mut log = Stream::operation(events)?;
    let gpu = log.startup(report)?;
    let mut book = ledger::Book::new(rows, origin)?;
    let mut r = Review {
        log,
        state: frame::State::default(),
        f: Value::Null,
        view: None,
        status: Value::Null,
        step: Focus,
        index: 0,
        clock: [0, 0],
        stops: vec![],
        shots: json!({}),
    };
    for (index, step) in EXPECTED.into_iter().enumerate() {
        r.step = step;
        r.index = index;
        r.run(&mut book)
            .with_context(|| format!("Step {index} {} at frame {}", step.name(), r.log.frames))?;
    }
    let mut summary = r.log.finish(result, &report["desktop"], &r.stops)?;
    summary["gpu"] = gpu;
    summary["stops"] = json!(r.stops);
    summary["shots"] = r.shots;
    summary["production"] = book.finish()?;
    Ok(summary)
}
