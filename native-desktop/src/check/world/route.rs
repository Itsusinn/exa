use super::{
    authority::Sample,
    input::{Batch, COMMIT, MESSAGE, PREEDIT},
    layout::{Layout, Target},
    Presented, Startup,
};
use anyhow::{ensure, Context, Result};
use exa_native_client::{
    input::{Capture, Key, Panel},
    settings::Mode,
    Flow,
};
use exa_native_ui::Action;

pub(super) const SHOTS: [&str; 6] = [
    "hud.png",
    "inventory.png",
    "body.png",
    "craft.png",
    "chat.png",
    "reopen.png",
];

#[derive(Clone, Copy, Default, Debug, PartialEq)]
pub(super) enum Stage {
    #[default]
    Focus,
    Navigate,
    Look(Target),
    Pressed(Target),
    Released(Target),
    Entering,
    Slot,
    Inventory,
    Journal,
    Composing,
    Committed,
    Holding,
    Draft,
    Sending,
    Echo,
    Closing,
    Resume,
    Stopping,
    Done,
}

#[derive(Default)]
pub(super) struct Route {
    pub stage: Stage,
    pub stops: usize,
    pub previous: Option<Sample>,
    pub live: Option<Sample>,
    pub shot: Option<&'static str>,
    pub saved: usize,
    origin: Option<Sample>,
    since: u64,
}

pub(super) struct Page<'a> {
    pub layout: &'a Layout,
    pub frame: &'a Presented,
    pub after: Panel,
    pub focus: Option<&'static str>,
    pub capture: Capture,
    pub consumes: bool,
    pub sample: Option<Sample>,
}

impl Route {
    /// 先验收请求再走宿主派发。拒绝任何未在本轮点选的启动、联网、保存设置或世界请求。
    pub fn action(
        &self,
        start: &Startup,
        action: Option<&Action>,
        request: bool,
    ) -> Result<&'static str> {
        use Stage::*;
        use Target::*;
        ensure!(request == (self.stage == Sending));
        Ok(match (self.stage, action) {
            (Released(Survival), Some(Action::Start(actual))) if self.stops < 2 => {
                let mut expected = start.clone();
                expected.launch.mode = Mode::Survival;
                ensure!(**actual == expected, "启动目标发生变化");
                "StartSurvival"
            }
            (Released(Home), Some(Action::Disconnect)) => "Disconnect",
            (Released(Exit), Some(Action::RequestExit)) if self.stops == 2 => "RequestExit",
            (Released(Survival | Home | Exit), _) => anyhow::bail!("缺少预期菜单操作"),
            (Sending, None) => "Chat",
            (_, None) => "None",
            _ => anyhow::bail!("拒绝派发意外操作"),
        })
    }

    fn observe(&mut self, page: &Page<'_>) -> Result<()> {
        use Stage::*;
        if let Some(last) = self.live {
            let current = page.sample.context("意外离开世界")?;
            current.follows(last)?;
            ensure!(
                current.slot == last.slot || self.stage == Slot && current.slot == 8,
                "意外选格"
            );
            if let Some(at) = self.origin {
                current.stationary(at)?;
            }
            if current.echo.is_some() {
                ensure!(
                    self.stage == Echo || last.echo.is_some(),
                    "发送前已出现回显"
                );
            }
            self.live = Some(current);
        } else if page.sample.is_some() {
            ensure!(self.stage == Entering);
        }
        if page.frame.saved {
            let file = self.shot.take().context("意外回读")?;
            ensure!(page.frame.scene.ready(false) && page.frame.solid > 0);
            ensure!(SHOTS.get(self.saved) == Some(&file));
            self.saved += 1;
        }
        Ok(())
    }

    /// 上一次实际布局已合格才请求回读。回读成功的这一帧也必须通过同一检查。
    fn snapshot(&mut self, index: usize, page: &Page<'_>) -> Result<bool> {
        if page.frame.saved {
            ensure!(self.saved == index + 1);
            return Ok(true);
        }
        ensure!(self.saved == index);
        self.shot = Some(SHOTS[index]);
        Ok(false)
    }

    pub fn advance(&mut self, page: Page<'_>) -> Result<Option<Batch>> {
        use Stage::*;
        use Target::*;
        self.observe(&page)?;
        let l = page.layout;
        let frame = page.frame;
        let after = page.after;
        let sample = || page.sample.context("缺少权威角色");
        let down = |target: Target| -> Result<_> {
            ensure!(after == target.page() && page.capture == Capture::Free);
            let pos = l.pixel(target, frame.size)?;
            Ok((Pressed(target), Some(Batch::Down(target.label(), pos))))
        };
        let (next, batch) = match self.stage {
            Focus => {
                ensure!(frame.flow == Flow::Home && l.panel == Panel::Home);
                (Look(Single), Some(Batch::Focus))
            }
            Look(Survival) => {
                ensure!(l.matches(Panel::SinglePlayer) && page.focus == Some("沙盒世界"));
                (Navigate, Some(Batch::Key(Key::Tab)))
            }
            Navigate => {
                ensure!(page.focus == Some("生存世界"));
                down(Survival)?
            }
            Look(target) => {
                let picture = match target {
                    Body => Some(1),
                    Bag => Some(2),
                    Back => Some(3),
                    _ => None,
                };
                ensure!(l.matches(target.page()));
                if let Some(index) = picture {
                    if !self.snapshot(index, &page)? {
                        return Ok(None);
                    }
                }
                down(target)?
            }
            Pressed(target) => {
                ensure!(after == target.page());
                if target == View {
                    ensure!(page.capture == Capture::Captured);
                } else {
                    ensure!(l.matches(target.page()) && page.capture == Capture::Free);
                }
                (Released(target), Some(Batch::Up(target.label())))
            }
            Released(target) => match target {
                Single if after == Panel::SinglePlayer => (Look(Survival), None),
                Survival if after == Panel::Busy => (Entering, None),
                View => {
                    let s = sample()?;
                    ensure!(page.capture == Capture::Captured && s.slot != 8 && !page.consumes);
                    self.since = s.tick;
                    (Slot, Some(Batch::Key(Key::Digit(9))))
                }
                Body if after == Panel::Body => (Look(Bag), None),
                Bag if after == Panel::Inventory => (Look(Craft), None),
                Craft if after == Panel::Craft => (Look(Back), None),
                Back if after == Panel::Inventory => (Look(Target::Journal), None),
                Target::Journal if after == Panel::Journal => (Stage::Journal, None),
                Home if matches!(after, Panel::Busy | Panel::Home) => {
                    self.previous = self.live.take();
                    self.origin = None;
                    (Stopping, None)
                }
                Exit if after == Panel::None => (Done, None),
                _ => anyhow::bail!("控件 {target:?} 未进入目标页 {after:?}"),
            },
            Entering => {
                ensure!(matches!(frame.flow, Flow::Entering | Flow::World));
                if frame.flow != Flow::World || !frame.scene.ready(false) || frame.solid == 0 {
                    return Ok(None);
                }
                let s = sample()?;
                ensure!(s.echo.is_none() && l.echoes == 0 && l.matches(Panel::None));
                ensure!(page.capture == Capture::Free && !page.consumes && after == Panel::None);
                if s.ack == 0 {
                    return Ok(None);
                }
                if let Some(first) = self.previous {
                    s.reopened(first)?;
                } else {
                    ensure!(s.slot != 8 && s.life == 1);
                }
                self.live = Some(s);
                if !self.snapshot(if self.stops == 0 { 0 } else { 5 }, &page)? {
                    return Ok(None);
                }
                if self.stops == 0 {
                    down(View)?
                } else {
                    (Look(Home), Some(Batch::Key(Key::Escape)))
                }
            }
            Slot => {
                let s = sample()?;
                ensure!(page.capture == Capture::Captured && !page.consumes);
                if s.slot != 8 || s.tick <= self.since {
                    return Ok(None);
                }
                self.origin = Some(s);
                (Inventory, Some(Batch::Key(Key::Tab)))
            }
            Inventory => {
                ensure!(page.capture == Capture::Free && after == Panel::Inventory);
                (Look(Body), None)
            }
            Stage::Journal => {
                ensure!(l.matches(Panel::Journal) && page.consumes && l.echoes == 0);
                (Composing, Some(Batch::Preedit))
            }
            Composing => {
                ensure!(l.matches(Panel::Journal) && l.has(PREEDIT) && !l.has(COMMIT));
                (Committed, Some(Batch::CommitEcho))
            }
            Committed => {
                ensure!(l.matches(Panel::Journal) && l.has(COMMIT) && !l.has(PREEDIT));
                self.since = sample()?.tick;
                (Holding, Some(Batch::HoldW))
            }
            Holding => {
                ensure!(l.matches(Panel::Journal) && l.has("河谷w"));
                if sample()?.tick <= self.since {
                    return Ok(None);
                }
                (Draft, Some(Batch::ReleaseAndDigit))
            }
            Draft => {
                ensure!(l.matches(Panel::Journal) && l.has(MESSAGE) && l.echoes == 0);
                (Sending, Some(Batch::Key(Key::Enter)))
            }
            Sending => {
                ensure!(after == Panel::Journal);
                self.since = sample()?.tick;
                (Echo, None)
            }
            Echo => {
                let s = sample()?;
                ensure!(l.matches(Panel::Journal) && !l.has(MESSAGE) && l.echoes <= 1);
                let Some(turn) = s.echo else { return Ok(None) };
                ensure!(turn >= self.since && turn <= s.tick);
                if l.echoes != 1 || s.tick <= turn {
                    ensure!(!frame.saved);
                    return Ok(None);
                }
                if !self.snapshot(4, &page)? {
                    return Ok(None);
                }
                (Closing, Some(Batch::Key(Key::Escape)))
            }
            Closing => {
                ensure!(after == Panel::None);
                (Resume, None)
            }
            Resume => {
                ensure!(l.matches(Panel::None) && !page.consumes && page.capture == Capture::Free);
                (Look(Home), Some(Batch::Key(Key::Escape)))
            }
            Stopping => {
                if frame.flow == Flow::Stopping {
                    return Ok(None);
                }
                ensure!(frame.flow == Flow::Home && after == Panel::Home && l.matches(Panel::Home));
                self.stops += 1;
                ensure!(self.stops <= 2);
                (Look(if self.stops == 1 { Single } else { Exit }), None)
            }
            Done => anyhow::bail!("退出后继续呈现"),
        };
        self.stage = next;
        Ok(batch)
    }
}
