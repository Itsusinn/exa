//! 随身物品、容器和身体共用一个输入归属。每帧 begin / show / finish，
//! 仅在 Menu::run_with 返回后消费 Output，再同步桌面面板。
use egui::{Event, PointerButton, RawInput};
use exa_native_client::{
    audio::Cue,
    controller::{Effects, Intent, Ui},
    input::{Command as Key, Panel},
    inventory::{Action, Chest, Drag, Inventory, Shortcut, Slot},
    Command, CommandError, Controller, Flow, Frame, Scope,
};
use exa_protocol::BodyPart;

mod body;
mod grid;
mod layout;
#[cfg(test)]
mod tests;

#[derive(Clone, Copy, PartialEq, Eq)]
enum Control {
    Page(Panel),
    Filter(grid::Filter),
    Cell(Slot),
    Part(BodyPart),
    Treat,
    Rest,
    Claim,
    Use(u8),
    Clear,
}

enum Choice {
    Page(Panel),
    Filter(grid::Filter),
    Submit(Action),
    Unavailable,
}

struct Press {
    control: Control,
    button: PointerButton,
    choice: Option<Choice>,
    drag: Option<Drag>,
}

#[derive(Clone, Copy, PartialEq, Eq)]
struct Stamp {
    scope: Scope,
    revision: u64,
    chest: Option<Chest>,
    storage: Option<u64>,
}

impl Stamp {
    fn read(game: &Controller) -> Option<Self> {
        let f = game.frame();
        let items = game.inventory();
        (f.flow == Flow::World && f.world.ready && (f.demo || items.is_some())).then(|| Self {
            scope: f.scope,
            revision: f.world.inventory.revision,
            chest: items.as_ref().and_then(Inventory::chest),
            storage: items
                .as_ref()
                .and_then(Inventory::container)
                .map(|c| c.revision),
        })
    }

    fn page(self, panel: Panel) -> Panel {
        match self.chest {
            Some(Chest::Waiting(_)) => Panel::RequestingChest,
            Some(Chest::Open(_)) if self.storage.is_some() => Panel::Chest,
            _ if matches!(panel, Panel::RequestingChest | Panel::Chest) => Panel::None,
            _ => panel,
        }
    }
}

#[derive(Default)]
pub struct State {
    stamp: Option<Stamp>,
    panel: Panel,
    epoch: u64,
    press: Option<Press>,
    filter: grid::Filter,
    focus: Option<Control>,
    notice: Option<&'static str>,
    pending: Option<(Scope, Panel, Choice)>,
    #[cfg(test)]
    hits: Vec<(Control, egui::Rect)>,
}

#[must_use]
pub struct Request {
    stamp: Stamp,
    epoch: u64,
    action: Action,
}

impl Request {
    pub fn action(&self) -> &Action {
        &self.action
    }

    /// 消耗原按钮票据一次。提交成功只代表控制器已受理，后续读取权威快照。
    pub fn dispatch(self, state: &mut State, game: &mut Controller) -> Effects<'static> {
        if state.epoch != self.epoch || Stamp::read(game) != Some(self.stamp) {
            return Effects {
                dispatch: Some(Err(CommandError::Stale)),
                ..Default::default()
            };
        }
        let out = game.dispatch(self.stamp.scope, Command::Inventory(self.action));
        state.notice = match &out.dispatch {
            Some(Ok(())) => None,
            Some(Err(CommandError::Stale)) => Some("物品或行动已变化，请重新选择。"),
            _ => Some("暂时无法执行，请检查当前状态。"),
        };
        out
    }
}

#[must_use]
pub struct Output {
    pub scope: Scope,
    pub ui: Option<Ui>,
    pub request: Option<Request>,
    pub cue: Option<Cue>,
    pub error: Option<CommandError>,
    pub consumed: bool,
}

#[must_use]
pub struct Pass<'a> {
    state: &'a mut State,
    frame: Frame<'a>,
    items: Option<Inventory<'a>>,
    active: bool,
    shown: bool,
    reveal_row: Option<egui::Rect>,
    sound: bool,
    choice: Option<Choice>,
    out: Output,
}

pub fn owns(panel: Panel) -> bool {
    matches!(
        panel,
        Panel::Inventory | Panel::Body | Panel::Chest | Panel::RequestingChest
    )
}

fn page(panel: Panel) -> Ui {
    Ui {
        panel,
        ..Default::default()
    }
}

/// 每次 tick 和开关容器的请求后，在分派下一事件前同步宿主记录的面板。
pub fn sync(game: &Controller, panel: Panel) -> Option<Ui> {
    let next = reconcile(Stamp::read(game), panel);
    (next != panel).then(|| page(next))
}

fn reconcile(stamp: Option<Stamp>, panel: Panel) -> Panel {
    match stamp {
        Some(s) => s.page(panel),
        None if owns(panel) => Panel::None,
        None => panel,
    }
}

impl State {
    /// 只投递尚未处理的控制器意图。其余原样交回，例如设备检查和斜杠聊天。
    /// 每批至多处理一个命令，不允许后续按键落到即将打开的新页面上。
    pub fn intent<'i>(&mut self, panel: Panel, intent: Intent<'i>) -> Option<Intent<'i>> {
        let scope = intent.scope;
        let choice = match intent.command {
            Key::Open(Panel::Inventory) => Choice::Page(Panel::Inventory),
            Key::Open(p @ (Panel::Body | Panel::Craft)) if panel == Panel::Inventory => {
                Choice::Page(p)
            }
            Key::Close(p) if p == panel && owns(p) && intent.inventory.is_none() => {
                Choice::Page(Panel::None)
            }
            _ if owns(panel) || panel == Panel::None => match intent.inventory {
                Some(Shortcut::Submit(action)) => Choice::Submit(action),
                Some(Shortcut::Unavailable) => Choice::Unavailable,
                _ => return Some(intent),
            },
            _ => return Some(intent),
        };
        self.pending.get_or_insert((scope, panel, choice));
        None
    }

    /// 每次失焦立即调用，即使在同一帧内重新获得焦点。
    pub fn reset(&mut self) {
        *self = Self {
            epoch: self.epoch.wrapping_add(1),
            ..Default::default()
        };
    }

    /// panel 是宿主当前页。箱子发布、超时和关闭一律跟随控制器。
    pub fn begin<'a>(
        &'a mut self,
        game: &'a Controller,
        panel: Panel,
        raw: &mut RawInput,
        ui_sound: bool,
    ) -> Pass<'a> {
        let frame = game.frame();
        let stamp = Stamp::read(game);
        let pending = self.pending.take();
        let current = reconcile(stamp, panel);
        let revised = self.stamp != stamp;
        let changed =
            self.panel != current || self.stamp.map(|s| s.scope) != stamp.map(|s| s.scope);
        if changed || !raw.focused || stamp.is_none() {
            self.reset();
        } else if revised {
            self.press = None;
        }
        self.stamp = stamp;
        self.panel = current;
        let active = raw.focused && stamp.is_some();
        let consumed = owns(panel) || owns(current) || pending.is_some();
        let mut out = Output {
            scope: frame.scope,
            ui: (current != panel).then(|| page(current)),
            request: None,
            cue: None,
            error: None,
            consumed,
        };
        let mut choice = None;
        if let Some((scope, origin, command)) = pending {
            if active && scope == frame.scope && panel == origin && current == panel {
                choice = Some(command);
            } else {
                out.error = Some(CommandError::Stale);
            }
        }
        if consumed {
            raw.events.retain(|event| {
                !matches!(event, Event::Key { .. } | Event::Text(_) | Event::Ime(_))
            });
            if !active
                || changed
                || revised
                || choice.is_some()
                || raw.events.contains(&Event::PointerGone)
            {
                self.press = None;
                raw.events
                    .retain(|e| !matches!(e, Event::PointerButton { pressed: true, .. }));
            }
        }
        Pass {
            state: self,
            frame,
            items: game.inventory(),
            active,
            shown: false,
            reveal_row: None,
            sound: ui_sound,
            choice,
            out,
        }
    }
}

impl Pass<'_> {
    pub fn panel(&self) -> Panel {
        self.state.panel
    }

    pub fn finish(mut self) -> Output {
        if !self.shown {
            self.state.press = None;
        }
        let (Some(stamp), Some(choice)) = (self.state.stamp, self.choice) else {
            return self.out;
        };
        self.state.press = None;
        self.state.notice = None;
        match choice {
            Choice::Page(p) => self.out.ui = Some(page(p)),
            Choice::Filter(filter) => self.state.filter = filter,
            Choice::Submit(action) => {
                self.out.request = Some(Request {
                    stamp,
                    epoch: self.state.epoch,
                    action,
                });
            }
            Choice::Unavailable => {
                self.out.error = Some(CommandError::Unavailable);
                self.state.notice = Some("当前无法执行这项操作。");
                return self.out;
            }
        }
        // 行动记录打开时由 HUD 本身提示。
        if self.sound
            && self
                .out
                .ui
                .as_ref()
                .is_none_or(|u| u.panel != Panel::Journal)
        {
            self.out.cue = Some(Cue::Click);
        }
        self.out
    }
}
