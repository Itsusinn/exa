use super::*;
use std::time::{Duration, Instant};

const FOREST: [f32; 3] = [-191.5, 53., 0.5];
const DESERT: [f32; 3] = [192.5, 88., 16.5];
const LAND: [f32; 3] = [-191.5, 43.002, 0.5];
const A: &str = "tp -191.5 53 0.5";
const B: &str = "tp 192.5 88 16.5";
const COMMANDS: [&str; 6] = ["fly on", A, B, A, B, A];
pub(super) const SHOTS: [&str; 5] = [
    "forest.png",
    "west.png",
    "desert.png",
    "return.png",
    "landing.png",
];

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub(super) enum Step {
    #[default]
    Focus,
    Single,
    Sandbox,
    Enter,
    Capture,
    Slash,
    Text,
    Submit,
    Dispatch,
    Wait,
    Resume,
    Aim,
    Survey,
    Photo,
    Turn,
    Move,
    Crossing,
    Rest,
    Home,
    Stop,
    Exit,
    Done,
}

pub(super) enum Click {
    Hover(&'static str, [f32; 2]),
    Down(&'static str),
    Up(&'static str),
}
pub(super) enum Input {
    Common(Batch),
    Chat(&'static str),
    West(Edge),
}

#[derive(Default)]
pub(super) struct Route {
    pub step: Step,
    pub click: Option<Click>,
    pub stops: usize,
    pub saved: usize,
    sent: usize,
    last: Option<Instant>,
    epoch: u64,
    first: Option<(u64, u64)>,
}

pub(super) struct Page<'a> {
    pub c: &'a Controls,
    pub frame: &'a Presented,
    pub ready: bool,
    pub layout: &'a Layout,
    pub sample: &'a Sample,
}

fn matches_position(p: [f32; 3], target: [f32; 3]) -> bool {
    p.into_iter().zip(target).all(|(x, v)| (x - v).abs() < 0.1)
}

impl Route {
    pub fn reserved(&self) -> Option<&'static str> {
        (self.step == Step::Photo).then(|| SHOTS[self.saved])
    }

    pub fn released(&self) -> Option<&'static str> {
        if let Some(Click::Up(name)) = self.click {
            Some(name)
        } else {
            None
        }
    }

    fn next(&mut self, step: Step, batch: Batch) -> Result<Option<Input>> {
        self.step = step;
        Ok(Some(Input::Common(batch)))
    }

    fn click(&mut self, l: &Layout, name: &'static str, step: Step) -> Result<Option<Input>> {
        let point = l.pixel(name)?;
        self.click = Some(Click::Hover(name, point));
        self.next(step, Batch::Hover(name, point))
    }

    fn settled(&self, page: &Page<'_>) -> bool {
        let w = page.c.game.frame().world;
        let p = w.authoritative_body();
        if !page.ready
            || !page.sample.ready(self.saved == 0)
            || !page.sample.foliage_ready()
            || page.layout.panel != Panel::None
            || !page.layout.has("hp")
        {
            return false;
        }
        let center = w.distant.center;
        match self.saved {
            0 | 3 => w.flying && matches_position(p.position, FOREST) && center == [-12, 0],
            1 => w.flying && p.position[0] < -192. && center[0] < -12 && center[1] == 0,
            2 => w.flying && matches_position(p.position, DESERT) && center == [12, 1],
            4 => {
                !w.flying && p.grounded && matches_position(p.position, LAND) && center == [-12, 0]
            }
            _ => false,
        }
    }

    pub fn advance(&mut self, page: Page<'_>) -> Result<Option<Input>> {
        use Step::*;
        let c = page.c;
        let l = page.layout;
        let after = c.ui.check_panel();
        let captured = c.game.capture() == super::Capture::Captured;
        let f = c.game.frame();
        let w = f.world;
        let epoch = w.distant.epoch;
        let p = w.authoritative_body().position;
        let key = Batch::Key;
        let camera = || c.game.camera().context("Missing survey camera");
        if let Some(click) = self.click.take() {
            return match click {
                Click::Hover(name, pos) => {
                    ensure!(!captured && l.pixel(name)? == pos);
                    if name == "视角" {
                        ensure!(after == Panel::None && !c.ui.consumes());
                    }
                    self.click = Some(Click::Down(name));
                    Ok(Some(Input::Common(Batch::Down(name, pos))))
                }
                Click::Down(name) => {
                    ensure!(
                        captured == (name == "视角"),
                        "Unexpected capture after pointer press"
                    );
                    self.click = Some(Click::Up(name));
                    Ok(Some(Input::Common(Batch::Up(name))))
                }
                Click::Up(name) => {
                    if name == "视角" {
                        ensure!(captured && after == Panel::None);
                    }
                    if name == "沙盒世界" {
                        ensure!(after == Panel::Busy);
                    }
                    Ok(None)
                }
            };
        }
        if !matches!(
            self.step,
            Focus | Single | Sandbox | Enter | Stop | Exit | Done
        ) {
            ensure!(f.flow == Flow::World && self.first.is_some());
        }
        match self.step {
            Focus => {
                ensure!(f.flow == Flow::Home && l.panel == Panel::Home);
                self.next(Single, Batch::Focus)
            }
            Single => self.click(l, "单人游戏", Sandbox),
            Sandbox => self.click(l, "沙盒世界", Enter),
            Enter => {
                ensure!(matches!(f.flow, Flow::Entering | Flow::World));
                if !page.ready || w.last_ack() == 0 || !page.sample.ready(false) {
                    return Ok(None);
                }
                ensure!(l.panel == Panel::None && l.has("free") && !captured);
                let source = f.frontier_source.context("No connected source")?;
                if let Some((generation, old)) = self.first {
                    ensure!(
                        self.stops == 1
                            && source != old
                            && f.generation > generation
                            && self.saved == 4
                    );
                    self.step = Survey;
                } else {
                    ensure!(!w.flying && self.stops == 0);
                    self.first = Some((f.generation, source));
                    self.step = Capture;
                }
                Ok(None)
            }
            Capture | Resume => {
                ensure!(!captured && after == Panel::None);
                if l.panel != Panel::None || l.consumes {
                    ensure!(matches!(l.panel, Panel::None | Panel::Journal));
                    return Ok(None);
                }
                let next = if self.step == Resume && matches!(self.sent, 2 | 3 | 6) {
                    Aim
                } else {
                    Slash
                };
                self.click(l, "视角", next)
            }
            Slash => {
                if self
                    .last
                    .is_some_and(|t| t.elapsed() < Duration::from_millis(620))
                {
                    return Ok(None);
                }
                self.next(Text, key(Key::Slash))
            }
            Text => {
                ensure!(l.panel == Panel::Journal && l.editing);
                self.step = Submit;
                Ok(Some(Input::Chat(COMMANDS[self.sent])))
            }
            Submit => {
                ensure!(
                    l.panel == Panel::Journal && l.has(&format!("/{}", COMMANDS[self.sent])),
                    "Command missing from journal"
                );
                self.next(Dispatch, key(Key::Enter))
            }
            Dispatch => {
                ensure!(l.panel == Panel::Journal && self.sent < COMMANDS.len());
                self.epoch = epoch;
                self.sent += 1;
                self.last = Some(Instant::now());
                self.step = Wait;
                Ok(None)
            }
            Wait => {
                ensure!(self
                    .last
                    .is_some_and(|t| t.elapsed() < Duration::from_secs(15)));
                let target = if matches!(self.sent, 3 | 5) {
                    DESERT
                } else {
                    FOREST
                };
                if !w.flying
                    || (self.sent != 1 && (epoch <= self.epoch || !matches_position(p, target)))
                {
                    return Ok(None);
                }
                self.next(Resume, key(Key::Escape))
            }
            Aim => {
                let [x, y, z] = camera()?.eye;
                // Look west of north after returning so the two forest readbacks are distinguishable.
                let offset = if self.sent == 6 { -7. } else { 7. };
                self.next(Survey, Batch::Aim([x + offset, y - 5.6, z - 20.]))
            }
            Survey | Photo => {
                if !self.settled(&page) {
                    ensure!(self.step != Photo, "Survey changed during readback");
                    return Ok(None);
                }
                ensure!(captured == (self.saved != 4));
                if self.step == Survey {
                    self.step = Photo;
                    return Ok(None);
                }
                ensure!(page.frame.saved);
                self.saved += 1;
                match self.saved {
                    1 => {
                        self.step = Turn;
                        Ok(None)
                    }
                    2 | 3 => {
                        self.step = Slash;
                        Ok(None)
                    }
                    4 | 5 => self.next(Home, key(Key::Escape)),
                    _ => anyhow::bail!("Unexpected survey frame"),
                }
            }
            Turn => {
                let [x, y, z] = camera()?.eye;
                self.next(Move, Batch::Aim([x, y - 20. * 0.55f32.tan(), z - 20.]))
            }
            Move => {
                ensure!(
                    camera()?.view.yaw.cos() > 0.99999
                        && (camera()?.view.pitch + 0.55).abs() < 1e-5
                );
                self.epoch = epoch;
                self.step = Crossing;
                Ok(Some(Input::West(Edge::Press)))
            }
            Crossing => {
                ensure!(w.flying && captured && p[0] > -240.);
                if p[0] > -202. {
                    return Ok(None);
                }
                self.step = Rest;
                Ok(Some(Input::West(Edge::Release)))
            }
            Rest => {
                if epoch > self.epoch
                    && (w.body.position[0] - p[0]).abs() < 0.01
                    && (camera()?.eye[0] - p[0]).abs() < 0.01
                {
                    self.step = Survey;
                }
                Ok(None)
            }
            Home => {
                ensure!(
                    l.panel == Panel::Pause && l.has("游戏菜单"),
                    "Missing pause menu title"
                );
                self.click(l, "返回主菜单", Stop)
            }
            Stop => {
                if f.flow == Flow::Stopping {
                    return Ok(None);
                }
                ensure!(page.frame.flow == Flow::Home && after == Panel::Home && self.stops < 2);
                self.stops += 1;
                self.step = if self.stops == 1 { Single } else { Exit };
                Ok(None)
            }
            Exit => self.click(l, "退出游戏", Done),
            Done => anyhow::bail!("Presented after exit"),
        }
    }
}
