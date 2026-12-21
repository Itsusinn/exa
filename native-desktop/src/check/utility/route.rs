//! 每个步骤只发送一次输入。悬停、按下、释放各占一个呈现帧。
use super::{
    authority::{Book, Sample, Status, IDS},
    Batch, Drawing, Layout, Presented, Startup,
};
use anyhow::{ensure, Context, Result};
use exa_native_client::{
    input::{Capture as Cursor, Key, Panel},
    settings::Mode,
    utility, Flow,
};
use exa_native_ui::Action;

pub(super) const SHOTS: [&str; 12] = [
    "hud.png",
    "fuel.png",
    "loaded.png",
    "shortage.png",
    "rejected.png",
    "produced.png",
    "claimed.png",
    "discard.png",
    "drain.png",
    "details.png",
    "reopen.png",
    "reserve.png",
];

#[derive(Default, Debug, Clone, Copy, PartialEq, Eq)]
pub(super) enum Stage {
    #[default]
    Focus,
    Single,
    Survival,
    Enter,
    Capture,
    Aim,
    Inspect,
    Wood,
    Coal,
    Fuel,
    Loaded,
    Review,
    Cancelled,
    Shortage,
    Max,
    Rejected,
    Power,
    Produced,
    Two,
    Three,
    Claimed,
    PurifierOff,
    GeneratorOff,
    Discard,
    Discarded,
    DrainFirst,
    DrainCancel,
    Drain,
    Details,
    Confirm,
    Drained,
    Reopen,
    Reserve,
    Pause,
    Home,
    Stop,
    Exit,
    Done,
}
#[derive(Clone, Copy, Debug)]
pub(super) enum Click {
    Hover(&'static str, [f32; 2]),
    Down(&'static str, [f32; 2]),
    Up(&'static str),
}
#[derive(Default)]
pub(super) struct Route {
    pub stage: Stage,
    pub click: Option<Click>,
    pub stops: usize,
    pub shot: Option<&'static str>,
    pub saved: usize,
    pub book: Book,
    pub ticket: Option<utility::Action>,
    pub live: Option<Sample>,
    previous: Option<Sample>,
    target: u64,
    close: bool,
    anchor: Option<Sample>,
    scroll: u8,
}

pub(super) struct Page<'a> {
    pub frame: &'a Presented,
    pub layout: &'a Layout,
    pub drawing: &'a Drawing,
    pub surface_ready: bool,
    pub after: Panel,
    pub after_consumes: bool,
    pub capture: Cursor,
    pub sample: Option<Sample>,
    pub ticket: Option<utility::Action>,
    pub after_status: Status,
}

impl Route {
    pub fn name(&self) -> String {
        format!("{:?}", self.stage)
    }
    pub fn request(&self) -> usize {
        use Stage::*;
        match (self.stage, self.click) {
            (Loaded, Some(Click::Up("装入第 12 格 × 1"))) => 1,
            (Shortage, Some(Click::Up("启动"))) => 2,
            (Power, Some(Click::Up("启动"))) => 3,
            (Claimed, Some(Click::Up("整批领取 3 份饮用水"))) => 4,
            (PurifierOff, Some(Click::Up("停机"))) => 5,
            (GeneratorOff, Some(Click::Up("停机"))) => 6,
            (Discarded, Some(Click::Up("确认弃置"))) => 7,
            (Drained, Some(Click::Up("确认排空"))) => 8,
            _ => 0,
        }
    }

    pub fn action(
        &self,
        start: &Startup,
        action: Option<&Action>,
        request: &str,
        panel: Panel,
    ) -> Result<&'static str> {
        use Stage::*;
        let up = if let Some(Click::Up(n)) = self.click {
            Some(n)
        } else {
            None
        };
        let expected =
            if self.close || panel == Panel::Inspection && up.is_some_and(|n| n != "展开详情") {
                "Inspection"
            } else {
                "None"
            };
        ensure!(expected == request);
        Ok(match (up, action) {
            (Some("生存世界"), Some(Action::Start(actual))) => {
                let mut wanted = start.clone();
                wanted.launch.mode = Mode::Survival;
                ensure!(
                    self.stage == Enter
                        && self.stops < 2
                        && panel == Panel::SinglePlayer
                        && **actual == wanted
                );
                "StartSurvival"
            }
            (Some("返回主菜单"), Some(Action::Disconnect))
                if self.stage == Stop && panel == Panel::Pause =>
            {
                "Disconnect"
            }
            (Some("退出游戏"), Some(Action::RequestExit))
                if self.stage == Done && panel == Panel::Home && self.stops == 2 =>
            {
                "RequestExit"
            }
            (Some("生存世界" | "返回主菜单" | "退出游戏"), _) => {
                anyhow::bail!("菜单目标不匹配")
            }
            (_, None) => expected,
            _ => anyhow::bail!("意外菜单操作"),
        })
    }

    fn next(&mut self, stage: Stage, input: Batch) -> Result<Option<Batch>> {
        self.stage = stage;
        Ok(Some(input))
    }

    fn click(&mut self, l: &Layout, name: &'static str, next: Stage) -> Result<Option<Batch>> {
        let p = l.pixel(name)?;
        self.click = Some(Click::Hover(name, p));
        self.next(next, Batch::Hover(name, p))
    }

    fn inspect(&mut self, id: u64) -> Result<Option<Batch>> {
        self.target = id;
        self.close = true;
        self.next(Stage::Capture, Batch::Key(Key::Escape))
    }

    fn snapshot(&mut self, index: usize, p: &Page<'_>) -> Result<bool> {
        ensure!(self.saved == index && p.frame.flow == Flow::World && p.frame.scene.ready(false));
        ensure!(p.surface_ready && p.frame.solid > 0 && p.drawing.devices == 4);
        if !p.frame.saved {
            ensure!(self.shot.is_none());
            self.shot = Some(SHOTS[index]);
            return Ok(false);
        }
        ensure!(self.shot.take() == Some(SHOTS[index]));
        self.saved += 1;
        Ok(true)
    }

    fn observe(&mut self, p: &Page<'_>) -> Result<()> {
        ensure!(p.frame.saved == self.shot.is_some());
        let Some(a) = &p.sample else {
            ensure!(self.live.is_none() && self.shot.is_none());
            return Ok(());
        };
        if let Some(old) = &self.live {
            a.follows(old, false)?;
        } else {
            ensure!(self.stage == Stage::Enter);
        }
        self.book.observe(a.status, a.tick, self.stops == 1)?;
        let n = self.request();
        if n > 0 {
            ensure!(a.inspection == Some(IDS[n - 1]) && a.ledger.matches(n - 1));
            self.anchor = Some(a.clone());
        }
        if matches!(self.click, Some(Click::Up("返回主菜单"))) {
            ensure!(self.book.receipts == 8 && self.anchor.is_none());
            ensure!(p.after_status == a.status || p.after_status == Status::default());
        } else {
            self.book.dispatch(n, a.status, p.after_status, a.tick)?;
        }
        let count = self.book.requests;
        ensure!(a.ledger.matches(count) || self.anchor.is_some() && a.ledger.matches(count - 1));
        if let Some(old) = &self.anchor {
            if count == self.book.receipts && a.tick >= self.book.ready_at {
                ensure!(
                    a.ledger.matches(count)
                        && a.revisions[IDS[count - 1] as usize - 1]
                            > old.revisions[IDS[count - 1] as usize - 1]
                );
                ensure!(if matches!(count, 1 | 4) {
                    a.inventory > old.inventory && a.slots != old.slots
                } else {
                    a.inventory == old.inventory && a.slots == old.slots
                });
                self.anchor = None;
            }
        } else if let Some(old) = &self.live {
            ensure!(a.slots == old.slots && a.inventory == old.inventory);
            if count != 3 || old.ledger.reserve == 6 {
                ensure!(a.ledger == old.ledger && a.revisions == old.revisions);
            }
        }
        if self.live.is_some() {
            self.live = Some(a.clone());
        }
        Ok(())
    }

    pub fn advance(&mut self, p: Page<'_>) -> Result<Option<Batch>> {
        use Stage::*;
        self.observe(&p)?;
        let l = p.layout;
        let f = p.frame;
        let sample = || p.sample.as_ref().context("缺少权威状态");
        if self.close {
            ensure!(
                l.panel == Panel::Inspection && p.after == Panel::None && p.capture == Cursor::Free
            );
            self.close = false;
            return Ok(None);
        }
        if let Some(click) = self.click.take() {
            ensure!(self.shot.is_none());
            if l.panel == Panel::Inspection {
                ensure!(sample()?.inspection == Some(self.target) && self.ticket == p.ticket);
            }
            return match click {
                Click::Hover(name, point) => {
                    ensure!(p.capture == Cursor::Free && l.pixel(name)? == point);
                    self.click = Some(Click::Down(name, point));
                    Ok(Some(Batch::Down(name, point)))
                }
                Click::Down(name, point) => {
                    ensure!((p.capture == Cursor::Captured) == (name == "视角"));
                    if name != "视角" {
                        ensure!(l.pixel(name)? == point);
                    }
                    self.click = Some(Click::Up(name));
                    Ok(Some(Batch::Up(name)))
                }
                Click::Up(name) => {
                    match name {
                        "生存世界" => ensure!(p.after == Panel::Busy),
                        "返回主菜单" => {
                            ensure!(matches!(p.after, Panel::Busy | Panel::Home));
                            self.previous = self.live.take();
                        }
                        "视角" => {
                            ensure!(p.capture == Cursor::Captured && p.after == Panel::None)
                        }
                        "展开详情" | "确认排空" | "确认弃置" | "取消" => {
                            ensure!(p.ticket.is_some() && self.ticket == p.ticket);
                            if name != "展开详情" {
                                self.ticket = None;
                            }
                        }
                        _ => {}
                    }
                    Ok(None)
                }
            };
        }
        if self.anchor.is_some() {
            return Ok(None);
        }
        if let Some(a) = &p.sample {
            if l.panel == Panel::Inspection {
                ensure!(
                    a.inspection == Some(self.target)
                        && p.capture == Cursor::Free
                        && l.has("设备检查")
                );
            }
        }
        match self.stage {
            Focus => {
                ensure!(f.flow == Flow::Home && l.panel == Panel::Home);
                self.next(Single, Batch::Focus)
            }
            Single => self.click(l, "单人游戏", Survival),
            Survival => self.click(l, "生存世界", Enter),
            Enter => {
                ensure!(matches!(f.flow, Flow::Entering | Flow::World));
                ensure!(!f.saved || f.scene.ready(false) && p.surface_ready && f.solid > 0);
                if f.flow != Flow::World
                    || !f.scene.ready(false)
                    || f.solid == 0
                    || !p.surface_ready
                    || sample()?.ack == 0
                {
                    return Ok(None);
                }
                let a = sample()?;
                ensure!(
                    l.panel == Panel::None
                        && l.has("hp")
                        && l.has("free")
                        && p.capture == Cursor::Free
                );
                ensure!(p.drawing.devices == 4 && a.status == Status::default());
                if let Some(old) = &self.previous {
                    a.follows(old, true)?;
                }
                self.live = Some(a.clone());
                if self.stops == 0 && !self.snapshot(0, &p)? {
                    return Ok(None);
                }
                self.target = 1;
                self.stage = Capture;
                Ok(None)
            }
            Capture => {
                ensure!(
                    p.capture == Cursor::Free && p.after == Panel::None && l.panel == Panel::None
                );
                if l.consumes || p.after_consumes {
                    return Ok(None);
                }
                self.click(l, "视角", if self.target == 0 { Pause } else { Aim })
            }
            Aim => {
                let point = match self.target {
                    1 => [29.5, 110.5, 30.5],
                    3 => [31.5, 110.5, 30.5],
                    4 => [33., 111.5, 31.],
                    _ => anyhow::bail!("意外瞄准目标"),
                };
                self.next(Inspect, Batch::Aim(point))
            }
            Inspect => {
                ensure!(sample()?.target == Some(self.target) && p.capture == Cursor::Captured);
                let stage = match (self.stops, self.book.receipts, self.target) {
                    (0, 0, 1) => Wood,
                    (0, 1, 3) => Cancelled,
                    (0, 2, 1) => Rejected,
                    (0, 3, 3) => Produced,
                    (0, 5, 1) => PurifierOff,
                    (0, 7, 4) => Discarded,
                    (1, 8, 1) => Reopen,
                    (1, 8, 3) => Reserve,
                    _ => anyhow::bail!("检查目标与进度不符"),
                };
                self.next(stage, Batch::Key(Key::E))
            }
            Pause => self.next(Home, Batch::Key(Key::Escape)),
            Home => {
                ensure!(l.panel == Panel::Pause && l.has("游戏菜单"));
                self.click(l, "返回主菜单", Stop)
            }
            Stop => {
                if f.flow == Flow::Stopping {
                    return Ok(None);
                }
                ensure!(f.flow == Flow::Home && p.after == Panel::Home);
                self.stops += 1;
                self.stage = if self.stops == 1 { Single } else { Exit };
                Ok(None)
            }
            Exit => self.click(l, "退出游戏", Done),
            Done => anyhow::bail!("退出后仍呈现"),
            _ => self.panel(&p, sample()?),
        }
    }

    fn panel(&mut self, p: &Page<'_>, a: &Sample) -> Result<Option<Batch>> {
        use Stage::*;
        let l = p.layout;
        ensure!(l.panel == Panel::Inspection && p.after == Panel::Inspection);
        let n = self.book.receipts;
        if self.stops == 0
            && n > 0
            && self.target == IDS[n - 1]
            && !matches!(self.stage, Details | Drain | DrainFirst)
        {
            ensure!(l.has(&format!("上次本人请求 #{n}")));
        }
        let review = matches!(
            self.stage,
            Review | Discard | DrainFirst | Drain | Details | Confirm
        );
        ensure!(review == p.ticket.is_some());
        if let Some(ticket) = p.ticket {
            ensure!(*self.ticket.get_or_insert(ticket) == ticket);
            if self.stage != Details {
                ensure!(l.has("取消") && l.summary.is_some());
                let summary = l.summary.as_deref().unwrap();
                if self.target == 1 {
                    ensure!(
                        summary
                            == format!(
                                "确认丢弃发电机 #1 全部 {} mJ 燃料？不返还物品。",
                                a.ledger.fuel
                            )
                    );
                    ensure!(l.has("确认弃置"));
                } else {
                    ensure!(summary.contains("不会获得饮用水") && l.has("确认排空"));
                    ensure!(
                        l.exact
                            == Some(format!(
                                "精确损耗　{} mol 原水，内能 {} J。",
                                a.ledger.moles, a.ledger.energy
                            ))
                    );
                }
            }
        }
        let shot = match self.stage {
            Fuel => {
                ensure!(l.selected == Some(12) && l.has("装入第 12 格 × 1"));
                Some(1)
            }
            Loaded => {
                ensure!(l.has("燃料余量　960 kJ"));
                Some(2)
            }
            Shortage => {
                if !a.shortage {
                    return Ok(None);
                }
                ensure!(l.has("shortage") && l.has("饮用水　可取 0 份"));
                Some(3)
            }
            Rejected if self.target == 3 => {
                ensure!(l.has("rejected") && l.has("饮用水　可取 0 份"));
                Some(4)
            }
            Produced => {
                if a.ledger.reserve != 6 {
                    return Ok(None);
                }
                ensure!(l.has("饮用水　可取 6 份") && l.amount == Some(1));
                Some(5)
            }
            Claimed => {
                ensure!(l.has("饮用水　可取 3 份"));
                Some(6)
            }
            Discard => Some(7),
            Drain => Some(8),
            Details => {
                ensure!(self.scroll != 0 || l.has("收起详情"));
                if !l.has("energy") || !l.has("moles") {
                    ensure!(self.scroll == 0 && !p.frame.saved);
                    self.scroll = 1;
                    return Ok(Some(Batch::Key(Key::PageDown)));
                }
                Some(9)
            }
            Reopen => {
                ensure!(l.has("燃料余量　0 J"));
                Some(10)
            }
            Reserve => {
                ensure!(l.has("饮用水　可取 3 份"));
                Some(11)
            }
            _ => None,
        };
        if let Some(index) = shot {
            if !self.snapshot(index, p)? {
                return Ok(None);
            }
        }
        match self.stage {
            Wood => {
                ensure!(l.has("燃料余量　0 J"));
                self.click(l, "第 1 格", Coal)
            }
            Coal => {
                ensure!(l.selected == Some(1) && l.has("装入第 1 格 × 1"));
                self.click(l, "第 12 格", Fuel)
            }
            Fuel => self.click(l, "装入第 12 格 × 1", Loaded),
            Loaded => self.click(l, "弃置燃料…", Review),
            Review => self.click(l, "取消", Cancelled),
            Cancelled if self.target == 1 => self.inspect(3),
            Cancelled => self.click(l, "启动", Shortage),
            Shortage => self.click(l, "64 份", Max),
            Max => {
                ensure!(l.amount == Some(64));
                self.click(l, "整批领取 64 份饮用水", Rejected)
            }
            Rejected if self.target == 3 => self.inspect(1),
            Rejected => self.click(l, "启动", Power),
            Power => self.inspect(3),
            Produced => self.click(l, "+1", Two),
            Two => {
                ensure!(l.amount == Some(2));
                self.click(l, "+1", Three)
            }
            Three => {
                ensure!(l.amount == Some(3));
                self.click(l, "整批领取 3 份饮用水", Claimed)
            }
            Claimed => self.click(l, "停机", PurifierOff),
            PurifierOff if self.target == 3 => self.inspect(1),
            PurifierOff => self.click(l, "停机", GeneratorOff),
            GeneratorOff => self.click(l, "弃置燃料…", Discard),
            Discard => self.click(l, "确认弃置", Discarded),
            Discarded if self.target == 1 => {
                ensure!(l.has("燃料余量　0 J"));
                self.inspect(4)
            }
            Discarded => self.click(l, "排空原水…", DrainFirst),
            DrainFirst => self.click(l, "取消", DrainCancel),
            DrainCancel => self.click(l, "排空原水…", Drain),
            Drain => self.click(l, "展开详情", Details),
            Details => {
                if self.scroll == 1 {
                    self.scroll = 2;
                    return self.next(Confirm, Batch::Key(Key::PageUp));
                }
                self.click(l, "确认排空", Drained)
            }
            Confirm => self.click(l, "确认排空", Drained),
            Drained | Reserve => self.inspect(0),
            Reopen => self.inspect(3),
            _ => anyhow::bail!("检查页阶段错误"),
        }
    }
}
