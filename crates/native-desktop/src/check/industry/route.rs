//! Consume one frame at a time. Check capture conditions on both reservation and readback.
use super::{
    authority::{Device, Sample, ITEMS},
    input::Batch,
    Drawing, Layout, Presented, Startup,
};
use anyhow::{ensure, Context, Result};
use exa_native_client::{
    input::{Capture, Key, Panel},
    settings::Mode,
    Flow,
};
use exa_native_ui::Action;
use serde_json::Value;

pub(super) const SHOTS: [&str; 12] = [
    "hud.png",
    "spec.png",
    "blocked.png",
    "valid.png",
    "meter.png",
    "inspect.png",
    "control.png",
    "report.png",
    "applied.png",
    "pause.png",
    "settings.png",
    "reopen.png",
];

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub(super) enum Stage {
    #[default]
    Focus,
    Single,
    Sandbox,
    Enter,
    CaptureChat,
    Slash,
    Text,
    Submit,
    Kit,
    CaptureTank,
    Select(usize),
    Selected(usize),
    Diameter,
    Height,
    Spec,
    CaptureBuild,
    Search(usize),
    Placed(usize),
    MeterSlot,
    Meter,
    Inspect,
    CapturePump,
    Pump,
    Toggle,
    Control,
    CaptureDesign,
    Design,
    Calculate,
    Report,
    Save,
    Saved,
    Changed,
    Imported,
    Frozen,
    CaptureTower,
    Applied,
    CapturePause,
    Background,
    Pause,
    Settings,
    Home,
    Stop,
    Exit,
    Done,
}

#[derive(Clone, Copy, Debug)]
pub(super) enum Click {
    Hover(&'static str, [f32; 2]),
    Down(&'static str),
    Up(&'static str),
}

#[derive(Default)]
pub(super) struct Route {
    pub stage: Stage,
    pub click: Option<Click>,
    pub stops: usize,
    pub shot: Option<&'static str>,
    pub saved: usize,
    pub live: Option<Sample>,
    previous: Option<Sample>,
    since: u64,
    search: usize,
    origin: Option<[i32; 3]>,
    inventory: u64,
    pump: Option<Device>,
    design: Value,
    revision: String,
    changed: String,
    pub file: Value,
}

pub(super) struct Page<'a> {
    pub frame: &'a Presented,
    pub layout: &'a Layout,
    pub drawing: &'a Drawing,
    pub surface_ready: bool,
    pub after: Panel,
    pub after_consumes: bool,
    pub capture: Capture,
    pub sample: Option<Sample>,
}

impl Route {
    pub fn name(&self) -> String {
        if let Some(file) = self.shot {
            return file.trim_end_matches(".png").to_owned();
        }
        format!("{:?}", self.stage)
    }

    pub fn action(
        &self,
        start: &Startup,
        action: Option<&Action>,
        request: &str,
        page: Panel,
    ) -> Result<&'static str> {
        let released = match self.click {
            Some(Click::Up(name)) => Some(name),
            _ => None,
        };
        let expected = match (released, self.stage, page) {
            (Some("应用并预览"), Stage::CaptureBuild, Panel::Build) => "Build",
            (Some("启动泵"), Stage::Control, Panel::Inspection) => "Inspection",
            (Some("计算设计"), Stage::Report, Panel::Design)
            | (Some("保存设计"), Stage::Saved, Panel::Design)
            | (Some("板数+"), Stage::Changed, Panel::Design)
            | (Some("导入设计"), Stage::Imported, Panel::Design)
            | (Some("用于建造"), Stage::Frozen, Panel::Design) => "Design",
            (None, Stage::Kit, Panel::Journal) if self.since == 0 => "Hud",
            (None, Stage::CapturePump | Stage::CaptureDesign, Panel::Inspection) => "Inspection",
            (None, Stage::CaptureTower, Panel::Design) => "Design",
            (None, Stage::CapturePause, Panel::Build) => "Build",
            _ => "None",
        };
        ensure!(
            request == expected,
            "Unexpected UI request {request}, expected {expected}"
        );
        Ok(match (released, action) {
            (Some("沙盒世界"), Some(Action::Start(actual))) if self.stops < 2 => {
                let mut expected = start.clone();
                expected.launch.mode = Mode::Sandbox;
                ensure!(
                    self.stage == Stage::Enter
                        && page == Panel::SinglePlayer
                        && **actual == expected
                );
                "StartSandbox"
            }
            (Some("返回主菜单"), Some(Action::Disconnect))
                if self.stage == Stage::Stop && page == Panel::Pause =>
            {
                "Disconnect"
            }
            (Some("退出游戏"), Some(Action::RequestExit))
                if self.stage == Stage::Done && self.stops == 2 && page == Panel::Home =>
            {
                "RequestExit"
            }
            (Some("沙盒世界" | "返回主菜单" | "退出游戏"), _) => {
                anyhow::bail!("Menu action mismatch")
            }
            (_, None) => expected,
            _ => anyhow::bail!("Refusing unsolicited menu action"),
        })
    }

    fn snapshot(&mut self, index: usize, frame: &Presented) -> Result<bool> {
        ensure!(self.saved == index && frame.flow == Flow::World);
        if !frame.saved {
            self.shot = Some(SHOTS[index]);
            return Ok(false);
        }
        ensure!(frame.scene.ready(false) && frame.solid > 0);
        ensure!(self.shot.take() == Some(SHOTS[index]));
        self.saved += 1;
        Ok(true)
    }

    fn next(&mut self, stage: Stage, input: Batch) -> Result<Option<Batch>> {
        self.stage = stage;
        Ok(Some(input))
    }

    fn click(&mut self, l: &Layout, name: &'static str, stage: Stage) -> Result<Option<Batch>> {
        let pixel = l.pixel(name)?;
        self.click = Some(Click::Hover(name, pixel));
        self.next(stage, Batch::Hover(name, pixel))
    }

    // Match the same preview across readback. Right-click only when placement is currently allowed.
    fn search_site(
        &mut self,
        i: usize,
        s: &Sample,
        frame: &Presented,
        d: &Drawing,
    ) -> Result<Option<Batch>> {
        ensure!(s.selected == Some(ITEMS[i]) && s.counts[i] == 2);
        ensure!(i != 0 || s.size == Some([3, 4]));

        let blocked = self.saved == 2;
        if let Some(origin) = accepted(s, i, blocked).filter(|_| d.preview > 0) {
            if self.shot.is_some() {
                ensure!(
                    self.origin == Some(origin),
                    "Placement changed during readback"
                );
            }
            self.origin = Some(origin);
            if i == 0 && !self.snapshot(if blocked { 2 } else { 3 }, frame)? {
                return Ok(None);
            }
            if !blocked {
                self.since = s.tick;
                self.inventory = s.inventory;
                return self.next(Stage::Placed(i), Batch::Place);
            }
            self.search = 0;
            return Ok(None);
        }
        ensure!(self.shot.is_none(), "Preview changed during readback");
        let point = candidate(i, blocked, s.position, self.search)
            .context("No verifiable preview, stopping construction")?;
        self.search += 1;
        Ok(Some(Batch::Aim(point)))
    }

    fn observe(&mut self, page: &Page<'_>) -> Result<()> {
        if let Some(old) = &self.live {
            let s = page.sample.as_ref().context("Left the world early")?;
            s.follows(old)?;
            if old.tank.is_some() {
                ensure!(s.tank == old.tank);
            }
            if let Some(p) = old.pump {
                ensure!(
                    s.pump == Some(p)
                        || self.stage == Stage::Control
                            && s.pump.is_some_and(|next| next.started(p))
                );
            }
            if s.inventory != old.inventory || s.counts != old.counts {
                ensure!(matches!(self.stage, Stage::Kit | Stage::Placed(_)));
            }
            if s.slot != old.slot {
                ensure!(matches!(self.stage, Stage::Selected(_) | Stage::MeterSlot));
            }
            if matches!(self.stage, Stage::MeterSlot | Stage::Meter) {
                ensure!(s.slots == old.slots);
            }
            self.live = Some(s.clone());
        } else if page.sample.is_some() {
            ensure!(self.stage == Stage::Enter);
        }
        ensure!(
            !page.frame.saved
                || self.shot.is_some() && page.frame.scene.ready(false) && page.frame.solid > 0
        );
        Ok(())
    }

    pub fn advance(&mut self, page: Page<'_>) -> Result<Option<Batch>> {
        use Stage::*;
        self.observe(&page)?;
        let l = page.layout;
        let frame = page.frame;
        let d = page.drawing;
        ensure!(!frame.saved || page.surface_ready);
        let s = || {
            page.sample
                .as_ref()
                .context("An online authoritative snapshot is required")
        };
        let key = Batch::Key;
        if let Some(click) = self.click.take() {
            ensure!(self.shot.is_none());
            return match click {
                Click::Hover(name, pixel) => {
                    ensure!(page.capture == Capture::Free && l.pixel(name)? == pixel);
                    if name == "视角" {
                        ensure!(page.after == Panel::None && !page.after_consumes);
                    }
                    self.click = Some(Click::Down(name));
                    Ok(Some(Batch::Down(name, pixel)))
                }
                Click::Down(name) => {
                    ensure!(
                        (page.capture == Capture::Captured) == (name == "视角"),
                        "View capture state does not match the click target"
                    );
                    self.click = Some(Click::Up(name));
                    Ok(Some(Batch::Up(name)))
                }
                Click::Up(name) => {
                    if name == "返回主菜单" {
                        self.previous = self.live.take();
                        ensure!(matches!(page.after, Panel::Busy | Panel::Home));
                    } else if name == "视角" {
                        ensure!(page.capture == Capture::Captured && page.after == Panel::None);
                    } else if name == "沙盒世界" {
                        ensure!(page.after == Panel::Busy);
                    } else if name == "应用并预览" {
                        ensure!(l.panel == Panel::Build && page.after == Panel::None);
                        ensure!(page.capture == Capture::Free);
                    }
                    Ok(None)
                }
            };
        }
        match self.stage {
            Focus => {
                ensure!(frame.flow == Flow::Home && l.panel == Panel::Home);
                self.next(Single, Batch::Focus)
            }
            Single => self.click(l, "单人游戏", Sandbox),
            Sandbox => self.click(l, "沙盒世界", Enter),
            Enter => {
                ensure!(matches!(frame.flow, Flow::Entering | Flow::World));
                if frame.flow != Flow::World
                    || !frame.scene.ready(false)
                    || frame.solid == 0
                    || s()?.ack == 0
                    || !page.surface_ready
                {
                    return Ok(None);
                }
                let a = s()?;
                ensure!(l.panel == Panel::None && l.has("hp") && l.has("free"));
                ensure!(page.capture == Capture::Free && a.kit.is_none());
                if let Some(old) = &self.previous {
                    a.reopened(old)?;
                    ensure!(d.devices == 2 && d.solid > 0 && a.column.is_null());
                } else {
                    ensure!(a.counts == [0; 3] && a.tank.is_none() && a.pump.is_none());
                }
                self.live = Some(a.clone());
                if !self.snapshot(if self.stops == 0 { 0 } else { 11 }, frame)? {
                    return Ok(None);
                }
                if self.stops == 0 {
                    self.stage = CaptureChat;
                    Ok(None)
                } else {
                    self.next(Home, key(Key::Escape))
                }
            }
            CaptureChat | CaptureTank | CaptureBuild | CapturePump | CaptureDesign
            | CaptureTower | CapturePause => {
                ensure!(!frame.saved && self.shot.is_none());
                ensure!(page.capture == Capture::Free && page.after == Panel::None);
                if l.panel != Panel::None {
                    ensure!(matches!(
                        (self.stage, l.panel),
                        (CaptureTank, Panel::Journal)
                            | (CapturePump | CaptureDesign, Panel::Inspection)
                            | (CaptureTower, Panel::Design)
                            | (CapturePause, Panel::Build)
                    ));
                    return Ok(None);
                }
                // Layout entry can retain the previous panel barrier. Wait another layout even if this pass clears it.
                if l.consumes && self.stage != CaptureChat {
                    return Ok(None);
                }
                ensure!(!page.after_consumes);
                let next = match self.stage {
                    CaptureChat => Slash,
                    CaptureTank => Select(0),
                    CaptureBuild => Search(0),
                    CapturePump => Select(1),
                    CaptureDesign => Design,
                    CaptureTower => Select(2),
                    CapturePause => Background,
                    _ => unreachable!(),
                };
                self.click(l, "视角", next)
            }
            Slash => {
                ensure!(s()?.counts == [0; 3] && s()?.kit.is_none() && d.devices == 0);
                self.next(Text, key(Key::Slash))
            }
            Text => {
                ensure!(l.panel == Panel::Journal && l.editing);
                self.next(Submit, Batch::Kit)
            }
            Submit => {
                ensure!(l.has("/industry kit") && s()?.kit.is_none());
                self.inventory = s()?.inventory;
                self.next(Kit, key(Key::Enter))
            }
            Kit => {
                let a = s()?;
                if self.since == 0 {
                    self.since = a.tick;
                }
                let Some(turn) = a.kit else { return Ok(None) };
                ensure!(turn >= self.since && a.inventory == self.inventory + 1);
                ensure!(a.counts == [2, 2, 1] && a.slots.iter().all(Option::is_some));
                self.next(CaptureTank, key(Key::Escape))
            }
            Select(i) => {
                let slot = s()?.slots[i].context("Target device missing from hotbar")?;
                self.since = s()?.tick;
                self.next(Selected(i), key(Key::Digit(slot + 1)))
            }
            Selected(i) => {
                let a = s()?;
                if a.tick <= self.since || a.selected != Some(ITEMS[i]) {
                    return Ok(None);
                }
                ensure!(Some(a.slot) == a.slots[i]);
                match i {
                    0 => self.next(Diameter, key(Key::B)),
                    1 => {
                        self.search = 0;
                        self.stage = Search(1);
                        Ok(None)
                    }
                    2 => self.next(Applied, key(Key::B)),
                    _ => unreachable!(),
                }
            }
            Diameter => {
                ensure!(
                    l.panel == Panel::Build && l.has("建造规格"),
                    "Build specification panel missing"
                );
                self.click(l, "直径+", Height)
            }
            Height => self.click(l, "高度+", Spec),
            Spec => {
                ensure!(l.has("capacity") && l.has("3") && l.has("4"));
                if !self.snapshot(1, frame)? {
                    return Ok(None);
                }
                self.click(l, "应用并预览", CaptureBuild)
            }
            Search(i) => self.search_site(i, s()?, frame, d),
            Placed(i) => {
                let a = s()?;
                ensure!(frame.flow == Flow::World && !frame.saved && self.shot.is_none());
                ensure!(frame.scene.current == 392 && frame.scene.columns == 49);
                ensure!(page.surface_ready && frame.solid > 0 && a.ack > 0);
                ensure!(l.panel == Panel::None && !l.consumes && !l.editing);
                ensure!(page.capture == Capture::Captured && page.after == Panel::None);
                ensure!(!page.after_consumes);
                let mut stock = if i == 0 { [2, 2, 1] } else { [1, 2, 1] };
                if a.inventory != self.inventory {
                    ensure!(a.inventory == self.inventory + 1);
                    stock[i] -= 1;
                }
                ensure!(a.counts == stock);
                let Some(dev) = [a.tank, a.pump][i] else {
                    return Ok(None);
                };
                ensure!(Some(dev.origin) == self.origin);
                ensure!(i == 0 || !dev.running);
                if a.counts[i] != 1 || a.tick < self.since + 7 || d.devices != i + 1 {
                    return Ok(None);
                }
                ensure!(a.inventory == self.inventory + 1 && d.solid > 0);
                // Wait for neighbouring cells to refresh before sending further input.
                if i == 0 {
                    d.meter.context("Tank has no instrument")?;
                }
                if frame.scene.pending > 0 {
                    return Ok(None);
                }
                if i == 0 {
                    let slot = a.slots[2].context("Missing column")?;
                    self.since = a.tick;
                    return self.next(MeterSlot, key(Key::Digit(slot + 1)));
                }
                self.pump = Some(dev);
                self.next(Pump, Batch::Aim(pump_aim(dev.origin)))
            }
            MeterSlot | Meter => {
                let a = s()?;
                ensure!(frame.flow == Flow::World && frame.scene.ready(false));
                ensure!(page.surface_ready && frame.solid > 0 && a.ack > 0);
                ensure!(l.panel == Panel::None && !l.consumes && !l.editing);
                ensure!(
                    page.capture == Capture::Captured
                        && page.after == Panel::None
                        && !page.after_consumes
                );
                ensure!(a.counts == [1, 2, 1] && a.pump.is_none() && a.column.is_null());
                ensure!(d.devices == 1 && d.solid > 0);
                let at = d.meter.context("Tank has no instrument")?;
                if self.stage == MeterSlot {
                    ensure!(!frame.saved && self.shot.is_none());
                    if a.tick <= self.since || !clear_meter(a, d) {
                        return Ok(None);
                    }
                    return self.next(Meter, Batch::Aim(meter_aim(at, a.eye)));
                }
                ensure!(clear_meter(a, d));
                let tank = a.tank.context("Tank disappeared")?;
                ensure!(a.target == Some(tank.id) && l.meter_hint(tank.id));
                if a.readings["liquid_m3"].is_null() || a.readings["pressure_pa"].is_null() {
                    return Ok(None);
                }
                ensure!(d.labels == 5 && d.readable() && d.bounds.is_some_and(meter_bounds));
                ensure!(d.matches_tank(tank.id, &a.readings));
                if !self.snapshot(4, frame)? {
                    return Ok(None);
                }
                self.next(Inspect, key(Key::E))
            }
            Inspect => {
                ensure!(l.panel == Panel::Inspection && l.has("liquid") && l.has("pressure"));
                ensure!(s()?.inspecting == Some(s()?.tank.context("Missing tank")?.id));
                if !self.snapshot(5, frame)? {
                    return Ok(None);
                }
                self.next(CapturePump, key(Key::Escape))
            }
            Pump => {
                ensure!(
                    s()?.target == Some(self.pump.context("Missing pump")?.id) && l.has("inspect")
                );
                self.next(Toggle, key(Key::E))
            }
            Toggle => {
                ensure!(l.panel == Panel::Inspection && s()?.inspecting == self.pump.map(|p| p.id));
                self.click(l, "启动泵", Control)
            }
            Control => {
                let a = s()?;
                if !a.confirmed {
                    return Ok(None);
                }
                let pump = a.pump.context("Missing new pump")?;
                ensure!(
                    pump.started(self.pump.context("Missing original pump")?)
                        && a.inspecting == Some(pump.id)
                );
                ensure!(
                    l.has("confirmed") && l.has("停止泵"),
                    "Pump start confirmation or stop control missing"
                );
                if !self.snapshot(6, frame)? {
                    return Ok(None);
                }
                self.next(CaptureDesign, key(Key::Escape))
            }
            Design => self.next(Calculate, key(Key::J)),
            Calculate => {
                ensure!(l.panel == Panel::Design && s()?.design["spec"]["trays"] == 6);
                self.click(l, "计算设计", Report)
            }
            Report => {
                let a = s()?;
                if !a.solved {
                    ensure!(matches!(
                        a.report["phase"].as_str(),
                        Some("Queued" | "Running")
                    ));
                    return Ok(None);
                }
                ensure!(l.has("matched"));
                if !self.snapshot(7, frame)? {
                    return Ok(None);
                }
                self.design = a.design.clone();
                self.revision.clone_from(&a.revision);
                self.stage = Save;
                Ok(None)
            }
            Save => self.click(l, "保存设计", Saved),
            Saved => {
                if !l.has("saved") {
                    return Ok(None);
                }
                ensure!(s()?.design == self.design && s()?.revision == self.revision);
                ensure!(self.file == self.design);
                self.click(l, "板数+", Changed)
            }
            Changed => {
                let a = s()?;
                ensure!(a.design["spec"]["trays"] == 7 && a.revision != self.revision);
                self.changed.clone_from(&a.revision);
                self.click(l, "导入设计", Imported)
            }
            Imported => {
                if !l.has("imported") {
                    return Ok(None);
                }
                let a = s()?;
                ensure!(a.revision != self.changed && a.revision != self.revision);
                ensure!(a.design == self.design && a.column.is_null());
                self.click(l, "用于建造", Frozen)
            }
            Frozen => {
                ensure!(l.has("frozen") && s()?.column == self.design);
                self.next(CaptureTower, key(Key::Escape))
            }
            Applied => {
                ensure!(
                    l.panel == Panel::Build && l.has("tower") && l.has("导入塔体设计"),
                    "Tower design import control missing"
                );
                ensure!(s()?.column == self.design);
                if !self.snapshot(8, frame)? {
                    return Ok(None);
                }
                self.next(CapturePause, key(Key::Escape))
            }
            Background => self.next(
                Pause,
                Batch::Aim(aim_beside(
                    d.meter.context("Missing background instrument")?,
                    s()?.eye,
                )),
            ),
            Pause => {
                if l.panel == Panel::None {
                    ensure!(d.readable());
                    return self.next(Pause, key(Key::Escape));
                }
                ensure!(
                    l.panel == Panel::Pause && l.has("游戏菜单") && d.readable(),
                    "Pause menu or instrument readings missing"
                );
                if !self.snapshot(9, frame)? {
                    return Ok(None);
                }
                self.click(l, "设置", Settings)
            }
            Settings => {
                ensure!(
                    l.panel == Panel::Settings && l.has("设置") && d.readable(),
                    "Settings panel or background instrument readings missing"
                );
                if !self.snapshot(10, frame)? {
                    return Ok(None);
                }
                self.next(Home, key(Key::Escape))
            }
            Home => {
                if l.panel == Panel::Settings && page.after == Panel::Pause {
                    return Ok(None);
                }
                ensure!(
                    l.panel == Panel::Pause && l.has("游戏菜单"),
                    "Pause menu did not reopen"
                );
                self.click(l, "返回主菜单", Stop)
            }
            Stop => {
                if frame.flow == Flow::Stopping {
                    return Ok(None);
                }
                ensure!(frame.flow == Flow::Home && page.after == Panel::Home);
                self.stops += 1;
                self.stage = if self.stops == 1 { Single } else { Exit };
                Ok(None)
            }
            Exit => self.click(l, "退出游戏", Done),
            Done => anyhow::bail!("Presented after exit"),
        }
    }
}

pub(super) fn accepted(s: &Sample, i: usize, blocked: bool) -> Option<[i32; 3]> {
    let (origin, invalid) = s.preview?;
    (invalid == blocked && (blocked || site(i, s.eye, origin))).then_some(origin)
}

/// These points define rays. Graze raised sides before scanning the slope in layers.
pub(super) fn candidate(
    i: usize,
    blocked: bool,
    position: [f32; 3],
    index: usize,
) -> Option<[f32; 3]> {
    let (fan, levels): (&[[i32; 2]], &[i32]) = match (i, blocked) {
        (0, true) => (
            &[[0, 0], [-1, 0], [0, -1], [-1, -1], [-2, -1], [-1, -2]],
            &[0],
        ),
        (0, false) => (
            &[
                [1, 3],
                [1, 4],
                [-2, 2],
                [-2, 3],
                [-3, 2],
                [-3, 1],
                [-1, 2],
                [-1, 3],
                [0, 3],
                [1, 2],
            ],
            &[0, -1, 1, -2, 2],
        ),
        (1, false) => (
            &[
                [-1, -3],
                [0, -2],
                [-2, -1],
                [2, -1],
                [2, -2],
                [-2, -2],
                [1, -2],
                [-1, -2],
            ],
            &[0, -1, 1, -2, 2],
        ),
        _ => return None,
    };
    let dy = *levels.get(index / fan.len())?;
    let [dx, dz] = fan[index % fan.len()];
    let [x, y, z] = position.map(f32::floor);
    Some([x + dx as f32 + 0.5, y + dy as f32, z + dz as f32 + 0.5])
}

pub(super) fn pump_aim(origin: [i32; 3]) -> [f32; 3] {
    origin.map(|n| n as f32 + 0.5)
}

// Select a column without a design. Wait for authoritative selection and previous preview replacement.
pub(super) fn clear_meter(a: &Sample, d: &Drawing) -> bool {
    Some(a.slot) == a.slots[2]
        && a.selected == Some(ITEMS[2])
        && a.column.is_null()
        && a.preview.is_none()
        && d.preview == 0
        && d.calls[1] == 0
}

pub(super) fn meter_bounds([x, y, u, v]: [f32; 4]) -> bool {
    x > 660. && y >= 160. && u <= 1280. && v <= 380. && u - x >= 60. && v - y >= 24.
}

// Lower the first reading view to clear health bars above and the crosshair and hints below.
pub(super) fn meter_aim(at: [f32; 3], eye: [f32; 3]) -> [f32; 3] {
    let mut point = aim_beside(at, eye);
    point[1] -= 0.29 * (at[0] - eye[0]).hypot(at[2] - eye[2]);
    point
}

// Offset left horizontally so text stays right of the crosshair and sidebar.
pub(super) fn aim_beside([a, b, c]: [f32; 3], [x, _, z]: [f32; 3]) -> [f32; 3] {
    let distance = (x - a).hypot(z - c);
    let scale = (0.27 * distance).clamp(0.28, 0.44) / distance;
    [a + (c - z) * scale, b, c + (x - a) * scale]
}

/// Use the 3x4 tank mount normal, quantity line height and eye distance. Place the pump opposite to preserve the return view.
pub(super) fn site(i: usize, [x, y, z]: [f32; 3], origin: [i32; 3]) -> bool {
    let [a, b, c] = origin.map(|v| v as f32);
    if i == 1 {
        return c + 0.5 < z && (x - a - 0.5).hypot(z - c - 0.5).hypot(y - b - 0.5) <= 3.5;
    }
    let nx = 0.48_f32 / 1.37;
    let nz = -(1. - nx * nx).sqrt();
    let dx = x - (a + 1.5 + nx * 1.3815);
    let dz = z - (c + 1.5 + nz * 1.3815);
    let distance = dx.hypot(dz).hypot(y - b - 1.739);
    i == 0 && (0.8..=2.2).contains(&distance) && dx * nx + dz * nz > distance * 0.8
}
