//! 每显示帧 begin 一次，在 Menu::run_with 中 show，最后 finish 一次。
//! 所有请求在布局结束后才可交给控制器。伤害与物品声音由桌面按权威变化触发。
use egui::{Context, Id, Pos2, RawInput, Rect, TextEdit, Ui};
use exa_native_client::{
    audio::Cue,
    controller::{self, Effects},
    input::{Capture, Focus, Panel},
    inventory::{Gather, Target},
    settings::Settings,
    Command, CommandError, Controller, Flow, Frame, Scope,
};

mod controls;
mod display;
mod readings;
#[cfg(test)]
mod tests;
mod utility;

use controls::Journal;
use readings::Feedback;
pub use utility::Utility;

#[derive(Clone, Copy, PartialEq, Eq)]
struct Identity {
    session: u64,
    source: Option<u64>,
    player: u32,
    life: u32,
    dead: bool,
}

fn identity(frame: &Frame<'_>) -> Option<Identity> {
    let m = frame.world;
    (frame.flow == Flow::World && m.ready && (frame.connected || frame.demo)).then(|| Identity {
        session: frame.generation,
        source: frame.frontier_source,
        player: m.player_id,
        life: m.survival.as_ref().map_or(0, |s| s.life.generation),
        dead: m.dead(),
    })
}

/// 领域面板仅补充已经求得的预览，不在 HUD 推断建造是否合法。
pub struct Hint<'a> {
    pub text: &'a str,
    pub invalid: bool,
}

pub struct View<'a> {
    pub settings: &'a Settings,
    pub panel: Panel,
    pub capture: Capture,
    pub target: Option<Target>,
    pub gather: Option<Gather>,
    pub hint: Option<Hint<'a>>,
    pub utility: Option<Utility>,
}

impl<'a> View<'a> {
    pub fn new(game: &Controller, panel: Panel, settings: &'a Settings) -> Self {
        let capture = game.capture();
        let items = (capture == Capture::Captured && panel == Panel::None)
            .then(|| game.inventory())
            .flatten();
        Self {
            settings,
            panel,
            capture,
            target: items.as_ref().and_then(|i| i.target()),
            gather: items.as_ref().and_then(|i| i.gather_hint()),
            hint: None,
            utility: None,
        }
    }
}

#[derive(Default)]
pub struct Hud {
    owner: Option<Identity>,
    journal: Journal,
    feedback: Feedback,
    regions: Vec<Rect>,
    // 隔离同一 egui 上下文里跨生命或跨焦点的按下、释放和滚动位置。
    epoch: u64,
    modal_scope: Option<Scope>,
    focused: bool,
    opening: bool,
    notice: String,
    retry_at: f64,
}

#[derive(Clone, Copy, PartialEq, Eq)]
pub enum Open {
    Journal,
    Slash,
}

#[derive(Clone, Copy)]
enum Click {
    Back,
    Close,
    Send,
    Successor,
    Home,
}

enum Action {
    Chat(String),
    Successor,
    Home,
}

/// 一次性操作，包括退场也要核对当时的身份和输入作用域。
#[must_use]
pub struct Request {
    owner: Identity,
    scope: Scope,
    epoch: u64,
    action: Action,
}

impl Request {
    pub fn dispatch(self, hud: &mut Hud, game: &mut Controller) -> Effects<'static> {
        let current = game.frame();
        if !hud.focused
            || self.epoch != hud.epoch
            || Some(self.owner) != hud.owner
            || identity(&current) != hud.owner
            || current.scope != self.scope
        {
            return Effects {
                dispatch: Some(Err(CommandError::Stale)),
                ..Default::default()
            };
        }
        let command = match self.action {
            Action::Home => return game.disconnect(),
            Action::Chat(text) => Command::Chat(text),
            Action::Successor => Command::NewCharacter,
        };
        let result = game.dispatch(self.scope, command);
        if !matches!(result.dispatch, Some(Ok(()))) {
            hud.notice = "请求未发送，请重试。".into();
            hud.retry_at = 0.;
        }
        result
    }
}

#[derive(Default)]
#[must_use]
pub struct Output {
    pub request: Option<Request>,
    pub ui: Option<controller::Ui>,
    pub cue: Option<Cue>,
    /// 模态面板包括最后一批事件。游玩时单独按 consumes 判断指针命中。
    pub consumed: bool,
}

#[must_use]
pub struct Pass<'a, 'w> {
    hud: &'a mut Hud,
    frame: &'a Frame<'w>,
    view: View<'a>,
    click: Option<Click>,
    close: Option<controller::Ui>,
    shown: bool,
    now: f64,
}

impl Hud {
    fn edit_id(&self) -> Id {
        Id::unique(("exa-chat", self.epoch))
    }

    fn forget_edit(&self, ctx: &Context) {
        let id = self.edit_id();
        ctx.memory_mut(|m| m.surrender_focus(id));
        TextEdit::store_state(ctx, id, Default::default());
    }

    /// 在分派事件前、每次失焦和会话变化时调用。返回 Some 时立即 set_ui。
    pub fn sync(
        &mut self,
        ctx: &Context,
        frame: &Frame<'_>,
        focused: bool,
    ) -> Option<controller::Ui> {
        let owner = identity(frame);
        let stale = self.modal_scope.is_some_and(|scope| scope != frame.scope);
        if self.owner != owner
            || self.focused != focused
            || frame.seat_pending && self.journal.open
            || stale
        {
            let close = self.journal.open && owner.is_some();
            self.forget_edit(ctx);
            *self = Self {
                epoch: self.epoch.wrapping_add(1),
                owner,
                focused,
                ..Default::default()
            };
            if close {
                return Some(controller::Ui::default());
            }
        }
        None
    }

    /// 用 StartCommand 的 scope，或背包按钮绘制时的 scope。开页按键不再投递文本。
    pub fn open(&mut self, frame: &Frame<'_>, scope: Scope, how: Open) -> Option<controller::Ui> {
        if !self.focused
            || self.owner.is_none()
            || self.owner != identity(frame)
            || frame.scope != scope
            || frame.world.dead()
            || frame.seat_pending
            || self.journal.open
            || how == Open::Slash && frame.demo
        {
            return None;
        }
        self.journal.open = true;
        self.opening = true;
        if how == Open::Slash {
            self.journal.draft = "/".into();
        }
        Some(controller::Ui {
            panel: Panel::Journal,
            focus: if frame.demo { Focus::None } else { Focus::Chat },
            ..Default::default()
        })
    }

    /// 按事件调用，指针使用 egui 逻辑坐标。捕获中没有自由指针，传 None。
    pub fn consumes(&self, pointer: Option<Pos2>) -> bool {
        self.journal.open
            || self.owner.is_some_and(|o| o.dead)
            || pointer.is_some_and(|p| self.regions.iter().any(|r| r.contains(p)))
    }

    /// 同步完输入归属后重新取 Frame。只传入属于当前界面的事件。
    pub fn begin<'a, 'w>(
        &'a mut self,
        ctx: &Context,
        frame: &'a Frame<'w>,
        raw: &mut RawInput,
        view: View<'a>,
    ) -> Pass<'a, 'w> {
        let previous = self.epoch;
        let close = self.sync(ctx, frame, raw.focused);
        if previous != self.epoch || !raw.focused {
            raw.events.clear();
        }
        self.regions.clear();
        self.modal_scope = (close.is_none() && self.consumes(None)).then_some(frame.scope);
        let click = self.journal.keys(raw, !frame.demo);
        Pass {
            hud: self,
            frame,
            view,
            click,
            shown: false,
            now: 0.,
            close,
        }
    }
}

impl Pass<'_, '_> {
    /// 每遍都绘制。Some 为其他游戏面板留出的区域，已避开上方生命警告。
    pub fn show(&mut self, ui: &mut Ui) -> Option<Rect> {
        let owner = self.hud.owner?;
        if !self.hud.focused {
            return None;
        }
        self.now = ui.input(|i| i.time);
        self.shown = true;
        let first = ui.ctx().current_pass_index() == 0;
        let mut content = ui.new_child(egui::UiBuilder::new().id_salt(("hud", self.hud.epoch)));
        let ui = &mut content;
        self.hud.regions.clear();
        let next = if owner.dead {
            self.death(ui)
        } else {
            if first {
                self.hud.feedback.update(self.frame, self.now);
            }
            if self.hud.journal.open || self.view.panel != Panel::None {
                let body = self.banner(ui);
                if !self.hud.journal.open {
                    return Some(body);
                }
                self.journal(ui, body)
            } else {
                self.play(ui);
                None
            }
        };
        if first && self.click.is_none() {
            self.click = next;
        }
        None
    }

    pub fn finish(self, ctx: &Context) -> Output {
        let hud = self.hud;
        let mut out = Output {
            ui: self.close,
            consumed: hud.consumes(None) || self.close.is_some(),
            ..Default::default()
        };
        let Some(owner) = hud.owner.filter(|_| self.shown) else {
            return out;
        };
        let sound = self.view.settings.ui_sound;
        if std::mem::take(&mut hud.opening) && sound {
            out.cue = Some(Cue::Click);
        }
        let Some(click) = self.click else {
            return out;
        };
        ctx.request_repaint();
        let action = match click {
            Click::Close | Click::Back => {
                hud.forget_edit(ctx);
                hud.journal.open = false;
                hud.journal.composing = false;
                hud.modal_scope = None;
                hud.notice.clear();
                out.ui = Some(controller::Ui {
                    panel: if matches!(click, Click::Back) {
                        Panel::Inventory
                    } else {
                        Panel::None
                    },
                    ..Default::default()
                });
                None
            }
            Click::Send => {
                if !hud.journal.valid() || self.frame.demo || !self.frame.connected {
                    return out;
                }
                let text = std::mem::take(&mut hud.journal.draft);
                hud.forget_edit(ctx);
                hud.notice = "请在行动记录中查看服务器回显。".into();
                Some(Action::Chat(text))
            }
            Click::Successor => {
                hud.retry_at = self.now + 3.;
                hud.notice = "等待服务器确认下一代…".into();
                Some(Action::Successor)
            }
            Click::Home => Some(Action::Home),
        };
        out.cue = sound.then_some(Cue::Click);
        out.request = action.map(|action| Request {
            owner,
            epoch: hud.epoch,
            scope: self.frame.scope,
            action,
        });
        out
    }
}
