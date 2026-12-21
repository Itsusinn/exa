//! Emit at most one input batch per present. Only the driver owns inter-frame state.
use super::{
    authority, input::Input, layout::Hit, plan::*, Batch, Controls, Drawing, Layout, Presented,
};
use anyhow::{ensure, Context, Result};
use exa_native_client::{
    crafting::Event,
    input::{Capture as Cursor, Edge, Key, Panel},
    Flow,
};
use serde_json::Value;

pub(super) const SHOTS: [&str; 15] = [
    "toolbox.png",
    "utility_tank.png",
    "utility_generator.png",
    "utility_purifier.png",
    "preview-02.png",
    "tank-line.png",
    "preview-06.png",
    "preview-08.png",
    "preview-11.png",
    "preview-15.png",
    "wired.png",
    "front.png",
    "east.png",
    "shutdown.png",
    "reopened.png",
];

#[derive(Debug, Default, Copy, Clone, PartialEq, Eq)]
pub(super) enum Stage {
    #[default]
    Focus,
    Single,
    Survival,
    Enter,
    Capture,
    Inventory,
    Craft,
    OpenCraft,
    JobTab,
    Recipe,
    Toolbox,
    Prepare,
    Start,
    Progress,
    Close,
    CloseCraft,
    Recapture,
    Walk,
    Select,
    Aim,
    Preview,
    Placed,
    TankLine,
    Wired,
    Front,
    East,
    Shutdown,
    Pause,
    Home,
    Stop,
    Reopened,
    Exit,
    Done,
}
use Stage::*;

#[derive(Default)]
pub(super) struct Route {
    pub stage: Stage,
    pub job: usize,
    pub site: usize,
    pub stops: usize,
    pub shot: Option<&'static str>,
    pub saved: usize,
    pub up: Option<&'static str>,
    pub request: u64,
    pub receipts: usize,
    pub placements: usize,
    pub book: authority::Book,
    click: Click,
    started: bool,
    selected: bool,
    walking: bool,
    leg: usize,
    aimed: bool,
    geometry: u64,
    placed: Option<u64>,
}
#[derive(Default)]
struct Click {
    hover: Option<Hit>,
    down: bool,
    stable: usize,
    scroll: Option<u128>,
    attempts: usize,
    view: u8,
}

impl Click {
    fn button(
        &mut self,
        us: u128,
        hit: &Option<Hit>,
        stage: Stage,
        name: &'static str,
    ) -> Result<Option<Input>> {
        if self.scroll.is_some_and(|t| us.saturating_sub(t) < 500_000) {
            return Ok(None);
        }
        if self.down {
            ensure!(
                hit.is_some() && hit == &self.hover,
                "target moved after press"
            );
            Ok(Some(Input::Shared(Batch::Up(name))))
        } else if let Some(h) = hit.as_ref() {
            let pixel = h.center();
            if self.hover.as_ref() != Some(h) {
                self.hover = Some(h.clone());
                self.stable = 0;
                return Ok(Some(Input::Shared(Batch::Hover(name, pixel))));
            }
            self.stable += 1;
            if self.scroll.is_some() && self.stable < 12 {
                return Ok(None);
            }
            self.down = true;
            Ok(Some(Input::Shared(Batch::Down(name, pixel))))
        } else {
            ensure!(
                matches!(stage, Recipe | Toolbox | Prepare | Start) && self.attempts < 32,
                "Missing fully visible control during {stage:?}"
            );
            self.attempts += 1;
            self.scroll = Some(us);
            self.hover = None;
            self.stable = 0;
            Ok(Some(Input::Scroll(if stage == Recipe {
                300.
            } else {
                840.
            })))
        }
    }
}
pub(super) struct Page<'a> {
    pub us: u128,
    pub c: &'a Controls,
    pub f: &'a Presented,
    pub l: &'a Layout,
    pub d: &'a Drawing,
    pub hit: Option<Hit>,
    pub surface: bool,
    pub sample: &'a Value,
}
impl Page<'_> {
    fn ready(&self) -> bool {
        self.f.flow == Flow::World
            && self.f.scene.ready(false)
            && self.f.solid > 0
            && self.surface
            && !self.sample.is_null()
            && self.c.game.frame().world.last_ack() > 0
            && self.d.devices == self.c.game.frame().world.terrain.equipment.len()
            && (self.d.devices == 0 || self.d.solid > 0 && self.d.calls[0] > 0)
    }
}

// The next layout resolves page changes. Do not click controls on the outgoing page.
fn page_change(stage: Stage, before: Panel, after: Panel) -> bool {
    matches!(
        (stage, before, after),
        (Craft, Panel::None, Panel::Inventory)
            | (OpenCraft, Panel::Inventory, Panel::Craft)
            | (CloseCraft, Panel::Craft, Panel::None)
    )
}

#[test]
fn page_change_is_directional_and_must_finish() {
    for (stage, from, to) in [
        (Craft, Panel::None, Panel::Inventory),
        (OpenCraft, Panel::Inventory, Panel::Craft),
        (CloseCraft, Panel::Craft, Panel::None),
    ] {
        assert!(page_change(stage, from, to));
        assert!(!page_change(stage, from, from));
        assert!(!page_change(stage, to, to));
        assert!(!page_change(stage, to, from));
    }
}

impl Route {
    pub(super) fn records_meters(&self) -> bool {
        self.aimed
            && matches!(
                self.stage,
                TankLine | Wired | Front | East | Shutdown | Reopened
            )
    }

    fn next(&mut self, s: Stage, b: Input) -> Result<Option<Input>> {
        self.stage = s;
        Ok(Some(b))
    }
    fn snapshot(&mut self, p: &Page<'_>, i: usize) -> Result<bool> {
        ensure!(self.saved == i && i < SHOTS.len() && p.ready());
        if !p.f.saved {
            ensure!(self.shot.is_none());
            self.shot = Some(SHOTS[i]);
            return Ok(false);
        }
        ensure!(self.shot.take() == Some(SHOTS[i]));
        self.saved += 1;
        Ok(true)
    }
    fn click(&mut self, p: &Page<'_>, name: &'static str, next: Stage) -> Result<Option<Input>> {
        let c = &mut self.click;
        if name == "视角" {
            ensure!(p.l.panel == Panel::None);
            if c.view < 2 {
                ensure!(p.c.game.capture() == Cursor::Free);
                if p.l.consumes || !p.l.has("左键开始控制视角") {
                    ensure!(c.view == 0);
                    return Ok(None);
                }
                c.view += 1;
                return Ok(Some(Input::Shared(if c.view == 1 {
                    Batch::Hover(name, [640., 400.])
                } else {
                    Batch::Down(name, [640., 400.])
                })));
            }
            ensure!(p.c.game.capture() == Cursor::Captured);
        } else {
            ensure!(p.c.game.capture() == Cursor::Free);
            let batch = c.button(p.us, &p.hit, self.stage, name)?;
            if !matches!(batch, Some(Input::Shared(Batch::Up(_)))) {
                return Ok(batch);
            }
        }
        self.click = Click::default();
        self.up = Some(name);
        self.next(next, Input::Shared(Batch::Up(name)))
    }

    fn walk(&mut self, p: &Page<'_>, goal: [f32; 2]) -> Result<(bool, Option<Input>)> {
        let w = p.c.game.frame().world;
        let [x, _, z] = w.body.position;
        let [a, _, b] = w.authoritative_body().position;
        let dx = goal[0] - x;
        let dz = goal[1] - z;
        if dx.hypot(dz) > 0.09 {
            let e = (!self.walking).then_some(Edge::Press);
            self.walking = true;
            let yaw = p.c.game.camera().context("missing camera")?.view.yaw;
            if e.is_none() && (dx.atan2(-dz) - yaw).abs() < 0.001 {
                return Ok((false, None));
            }
            return Ok((false, Some(Input::Walk(goal, e))));
        }
        if self.walking {
            self.walking = false;
            return Ok((false, Some(Input::Walk(goal, Some(Edge::Release)))));
        }
        Ok((
            p.ready() && (goal[0] - a).hypot(goal[1] - b) <= 0.09 && p.sample["moving"] == false,
            None,
        ))
    }

    pub fn advance(&mut self, p: Page<'_>) -> Result<Option<Input>> {
        let g = &p.c.game;
        let w = g.frame().world;
        let panel = p.l.panel;
        ensure!(p.f.saved == self.shot.is_some());
        if p.f.saved {
            ensure!(p.ready());
        }
        if matches!(
            self.stage,
            JobTab | Recipe | Toolbox | Prepare | Start | Progress | Close
        ) {
            ensure!(panel == Panel::Craft);
        }
        if matches!(
            self.stage,
            Walk | Select
                | Aim
                | Preview
                | Placed
                | TankLine
                | Wired
                | Front
                | East
                | Shutdown
                | Reopened
                | Pause
        ) {
            ensure!(panel == Panel::None && g.capture() == Cursor::Captured && !p.l.consumes);
        }
        match self.stage {
            Focus => {
                ensure!(panel == Panel::Home);
                self.next(Single, Input::Shared(Batch::Focus))
            }
            Single => {
                ensure!(panel == Panel::Home);
                self.click(&p, "单人游戏", Survival)
            }
            Survival => {
                ensure!(panel == Panel::SinglePlayer);
                self.click(&p, "生存世界", Enter)
            }
            Enter => {
                ensure!(matches!(p.f.flow, Flow::Entering | Flow::World));
                if p.ready() {
                    ensure!(panel == Panel::None && g.capture() == Cursor::Free);
                    self.stage = Capture;
                }
                Ok(None)
            }
            Capture | Recapture => {
                if !p.ready() {
                    return Ok(None);
                }
                let next = if self.stops == 1 {
                    Reopened
                } else if self.stage == Capture {
                    Inventory
                } else {
                    Walk
                };
                let input = self.click(&p, "视角", next)?;
                if self.stage == Walk {
                    self.site = 1;
                }
                Ok(input)
            }
            Inventory => self.next(Craft, Input::Tap(Key::Tab)),
            Craft | OpenCraft | CloseCraft => {
                ensure!(page_change(self.stage, panel, p.c.ui.check_panel()));
                ensure!(!p.f.saved && p.hit.is_none() && g.capture() == Cursor::Free);
                if self.stage == Craft {
                    return self.next(OpenCraft, Input::Tap(Key::C));
                }
                if self.stage == OpenCraft {
                    self.job = 1;
                    self.stage = JobTab;
                } else {
                    self.stage = Recapture;
                }
                Ok(None)
            }
            JobTab => self.click(&p, "tab", Recipe),
            Recipe => self.click(&p, "recipe", if self.job == 5 { Toolbox } else { Prepare }),
            Toolbox => self.click(&p, "toolbox", Prepare),
            Prepare => self.click(&p, "prepare", Start),
            Start => {
                let v = g.craft_state();
                let s = v.selection.context("missing prepared selection")?;
                ensure!(
                    s.recipe_id == format!("exa:{}", JOBS[self.job - 1].0)
                        && s.target_slot == (self.job == 5).then_some(13)
                        && v.pending_id.is_none()
                );
                if !p.l.has("尚未开工") && self.click.scroll.is_none() {
                    ensure!(!p.f.saved);
                    return Ok(None);
                }
                if self.job == 5 && self.saved == 0 && !self.snapshot(&p, 0)? {
                    return Ok(None);
                }
                self.click(&p, "start", Progress)
            }
            Progress => self.progress(&p),
            Close => self.next(CloseCraft, Input::Tap(Key::Tab)),
            Walk => {
                let (x, z, ..) = PLAN[self.site - 1];
                let goal = match (self.site, self.leg) {
                    (6, 0) => [35.5, 43.5],
                    (6, 1) => [35.5, 36.5],
                    _ => [
                        x as f32 + 0.5,
                        z as f32 + if self.site <= 5 { 3.5 } else { -2.5 },
                    ],
                };
                let (done, input) = self.walk(&p, goal)?;
                if done {
                    if self.site == 6 && self.leg < 2 {
                        self.leg += 1;
                    } else {
                        self.leg = 0;
                        self.stage = Select;
                    }
                }
                Ok(input)
            }
            Select => {
                let slot = PLAN[self.site - 1].2 as u8;
                if !self.selected {
                    self.selected = true;
                    return Ok(Some(Input::Shared(Batch::Key(Key::Digit(slot + 1)))));
                }
                if w.inventory.selected == slot && p.ready() {
                    self.stage = Aim;
                    self.selected = false;
                }
                Ok(None)
            }
            Aim => {
                let (x, z, ..) = PLAN[self.site - 1];
                self.next(
                    Preview,
                    Input::Shared(Batch::Aim([x as f32 + 0.5, 48., z as f32 + 0.5])),
                )
            }
            Preview => {
                ensure!(p.ready());
                ensure!(p.sample["preview"].is_object());
                if let Some(i) = match self.site {
                    2 => Some(4),
                    6 => Some(6),
                    8 => Some(7),
                    11 => Some(8),
                    15 => Some(9),
                    _ => None,
                } {
                    if !self.snapshot(&p, i)? {
                        return Ok(None);
                    }
                }
                self.geometry = w.equipment_geometry_revision;
                self.next(Placed, Input::Shared(Batch::Place))
            }
            Placed => {
                ensure!(w.inventory.selected as usize == PLAN[self.site - 1].2);
                if w.inventory.revision != 15 + self.site as u64
                    || w.terrain.equipment.len() != self.site
                    || w.equipment_geometry_revision <= self.geometry
                {
                    return Ok(None);
                }
                let tick = w
                    .online()
                    .and_then(|o| o.tick())
                    .context("missing placement tick")?;
                if tick - *self.placed.get_or_insert(tick) < 7 || !p.ready() {
                    return Ok(None);
                }
                self.placed = None;
                self.placements += 1;
                self.stage = match self.site {
                    5 => TankLine,
                    15 => Wired,
                    _ => {
                        self.site += 1;
                        Walk
                    }
                };
                Ok(None)
            }
            TankLine | Wired | Front | East | Shutdown | Reopened => {
                let (i, goal, next) = match self.stage {
                    TankLine => (5, None, Walk),
                    Wired => (10, None, Front),
                    Front => (11, Some([30.5, 31.75]), East),
                    East => (12, Some([34.5, 33.5]), Shutdown),
                    Shutdown => (13, Some([30.5, 34.5]), Pause),
                    _ => (14, None, Pause),
                };
                if !self.aimed {
                    if let Some(goal) = goal {
                        let (done, input) = self.walk(&p, goal)?;
                        if !done {
                            return Ok(input);
                        }
                    }
                    if !p.ready() {
                        return Ok(None);
                    }
                    self.aimed = true;
                    // Keep the saved position fixed but distinguish the three views by their headings.
                    let x = match self.stage {
                        Shutdown => 29.6,
                        Reopened => 31.4,
                        _ => 30.5,
                    };
                    return Ok(Some(Input::Shared(Batch::Aim([x, 48.8, 40.]))));
                }
                // The player is on the +Z side of the pipes. The meters face -Z and can be culled.
                if !p.ready() || !meters(self.stage, p.d) {
                    ensure!(!p.f.saved);
                    return Ok(None);
                }
                if self.snapshot(&p, i)? {
                    self.aimed = false;
                    if self.stage == TankLine {
                        self.site += 1;
                    }
                    self.stage = next;
                }
                Ok(None)
            }
            Pause => self.next(Home, Input::Shared(Batch::Key(Key::Escape))),
            Home => {
                ensure!(panel == Panel::Pause);
                self.click(&p, "返回主菜单", Stop)
            }
            Stop => {
                if p.f.flow == Flow::Stopping {
                    return Ok(None);
                }
                ensure!(p.f.flow == Flow::Home && panel == Panel::Home);
                self.stops += 1;
                self.stage = if self.stops == 1 { Single } else { Exit };
                Ok(None)
            }
            Exit => {
                ensure!(panel == Panel::Home);
                self.click(&p, "退出游戏", Done)
            }
            Done => anyhow::bail!("unexpected present after exit"),
        }
    }

    fn progress(&mut self, p: &Page<'_>) -> Result<Option<Input>> {
        let g = &p.c.game;
        let v = g.craft_state();
        let owner = v.owner.context("missing craft owner")?;
        let rev = g.frame().world.inventory.revision;
        if let Some(id) = v.pending_id {
            ensure!(id == self.request && !self.started && rev + 1 == self.job as u64);
            return Ok(None);
        }
        ensure!(
            owner.request_id == self.request
                && owner
                    .result
                    .as_ref()
                    .is_some_and(|r| r.request_id == self.request)
        );
        let (name, ticks, ..) = JOBS[self.job - 1];
        if let Some(a) = &owner.active {
            ensure!(
                a.action_id == self.request
                    && v.event == Some(Event::Started)
                    && rev + 1 == self.job as u64
            );
            ensure!(
                a.recipe_id == format!("exa:{name}")
                    && a.target_slot == (self.job == 5).then_some(13)
                    && a.total_ticks == ticks
                    && a.remaining_ticks <= ticks
            );
            if a.remaining_ticks == 0
                || a.remaining_ticks == ticks
                || !p.l.has(&format!("行动 #{}　", self.request))
            {
                ensure!(!p.f.saved);
                return Ok(None);
            }
            if !self.started {
                if let Some(i) = match self.job {
                    6 => Some(1),
                    13 => Some(2),
                    15 => Some(3),
                    _ => None,
                } {
                    if !self.snapshot(p, i)? {
                        return Ok(None);
                    }
                }
                self.started = true;
            }
            return Ok(None);
        }
        ensure!(self.started && v.event == Some(Event::Completed) && !p.f.saved);
        if rev + 1 == self.job as u64 {
            return Ok(None);
        }
        ensure!(rev == self.job as u64);
        self.receipts += 1;
        self.started = false;
        if self.job == 15 {
            self.stage = Close;
        } else {
            self.job += 1;
            self.stage = JobTab;
        }
        Ok(None)
    }
}
fn meters(stage: Stage, d: &Drawing) -> bool {
    if stage != TankLine && (d.glyphs == 0 || d.labels == 0) {
        return false;
    }
    [
        (1, "Tag", "TK  常压罐  #1"),
        (5, "Tag", "TK  常压罐  #5"),
        (1, "Quantity", "液量  0.0%"),
        (5, "Quantity", "液量  0.0%"),
        (2, "Control", "已关闭"),
        (3, "Control", "开度  100.0%"),
    ]
    .iter()
    .all(|&(id, role, text)| {
        d.rows
            .iter()
            .any(|r| r[0] == id && r[1] == role && r[2] == text)
    })
}

#[test]
fn meters_require_both_tanks_and_correct_controls() {
    let mut d = Drawing {
        rows: vec![
            serde_json::json!([1, "Tag", "TK  常压罐  #1"]),
            serde_json::json!([5, "Tag", "TK  常压罐  #5"]),
            serde_json::json!([2, "Control", "已关闭"]),
            serde_json::json!([3, "Control", "开度  100.0%"]),
        ],
        ..Default::default()
    };
    assert!(!meters(TankLine, &d));
    d.rows
        .push(serde_json::json!([1, "Quantity", "液量  0.0%"]));
    d.rows
        .push(serde_json::json!([5, "Quantity", "液量  无读数"]));
    assert!(!meters(TankLine, &d));
    d.rows[5][2] = serde_json::json!("液量  0.0%");
    assert!(meters(TankLine, &d));
    for s in [Wired, Front, East, Shutdown, Reopened] {
        assert!(!meters(s, &d));
    }
    d.glyphs = 30;
    d.labels = 4;
    assert!(meters(Reopened, &d));
    d.rows[2][2] = serde_json::json!("已启用");
    assert!(!meters(TankLine, &d) && !meters(Reopened, &d));
}

#[test]
fn scroll_waits_for_stable_hit_and_release_rechecks_geometry() -> Result<()> {
    let mut click = Click::default();
    let step = |c: &mut Click, us, h: &Option<Hit>| c.button(us, h, Recipe, "recipe");
    let h = Some(Hit::test_at(200.));
    let q = Some(Hit::test_at(201.));
    ensure!(matches!(
        step(&mut click, 0, &None)?,
        Some(Input::Scroll(_))
    ));
    ensure!(step(&mut click, 499999, &h)?.is_none());
    ensure!(matches!(
        step(&mut click, 500000, &h)?,
        Some(Input::Shared(Batch::Hover(..)))
    ));
    for i in 1..12 {
        ensure!(step(&mut click, 500000 + i, &h)?.is_none());
    }
    ensure!(matches!(
        step(&mut click, 500012, &q)?,
        Some(Input::Shared(Batch::Hover(..)))
    ));
    for i in 1..12 {
        ensure!(step(&mut click, 500012 + i, &q)?.is_none());
    }
    ensure!(matches!(
        step(&mut click, 500024, &q)?,
        Some(Input::Shared(Batch::Down(..)))
    ));
    ensure!(step(&mut click, 500025, &h).is_err());
    ensure!(step(&mut click, 500025, &None).is_err());
    ensure!(matches!(
        step(&mut click, 500025, &q)?,
        Some(Input::Shared(Batch::Up("recipe")))
    ));
    Ok(())
}
