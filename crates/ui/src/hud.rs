//! Begin once per display frame, show inside Menu::run_with and finish once.
//! Dispatch after layout only. The desktop triggers damage and item sounds from authoritative changes.
use egui::{Context, Id, Pos2, RawInput, Rect, TextEdit, Ui};
use exa_client_runtime::{
    audio::Cue,
    controller::{self, Effects},
    industry::ActorHint,
    input::{Capture, Focus, Panel},
    inventory::{Gather, Target},
    settings::Settings,
    Command, CommandError, Controller, Flow, Frame, Scope,
};

mod alerts;
mod controls;
mod display;
mod goals;
pub(crate) use goals::opening_recipe;
mod readings;
mod survival;
mod target;
#[cfg(test)]
mod tests;
mod utility;

use controls::Journal;
use readings::Feedback;
pub use utility::Utility;

#[derive(Clone, Copy, PartialEq, Eq)]
pub(crate) struct Identity {
    session: u64,
    source: Option<u64>,
    player: u32,
    life: u32,
    dead: bool,
}

pub(crate) fn identity(frame: &Frame<'_>) -> Option<Identity> {
    let m = frame.world;
    (frame.flow == Flow::World && m.ready && (frame.connected || frame.demo)).then(|| Identity {
        session: frame.generation,
        source: frame.frontier_source,
        player: m.player_id,
        life: m
            .survival
            .as_ref()
            .filter(|_| {
                !frame.demo && matches!(m.calendar, Some((exa_protocol::GameMode::Survival, _)))
            })
            .map_or(0, |s| s.life.generation),
        dead: m.dead(),
    })
}

/// Domain panels supply computed previews. The HUD never infers placement validity.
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
    provision_pending: bool,
    block: Option<exa_client_runtime::industry::BlockHint>,
    actor: Option<ActorHint>,
    details: bool,
    temperatures: Option<&'a exa_client_runtime::design::Temperatures>,
    preview: Option<exa_client_runtime::inventory::Preview<'a>>,
    pub hint: Option<Hint<'a>>,
    pub utility: Option<Utility>,
    pub weather: Option<exa_client_runtime::weather::Weather>,
    craft_pending: bool,
    craft_prepared: bool,
    action: Option<(std::time::Instant, &'a controller::ActionNotice)>,
}

impl<'a> View<'a> {
    pub fn new(game: &'a Controller, panel: Panel, settings: &'a Settings) -> Self {
        let capture = game.capture();
        let aim = (panel == Panel::None)
            .then(|| game.crosshair())
            .flatten()
            .unwrap_or_default();
        Self {
            settings,
            panel,
            capture,
            target: aim.target,
            gather: aim.gather,
            actor: aim.actor,
            provision_pending: game.inventory().is_some_and(|i| i.provision_pending()),
            block: aim.block,
            details: game.target_details_held(),
            temperatures: game.column_temperatures(),
            preview: game.container_preview(),
            hint: None,
            utility: None,
            weather: None,
            action: game.action_notice(),
            craft_prepared: panel == Panel::Craft && game.craft_state().selection.is_some(),
            craft_pending: game.frame().world.craft_view().is_some()
                && game.craft_state().pending_id.is_some(),
        }
    }
}

#[derive(Default)]
pub struct Hud {
    owner: Option<Identity>,
    journal: Journal,
    feedback: Feedback,
    goals: goals::Goals,
    pit_until: Option<f64>,
    regions: Vec<Rect>,
    // Isolate press, release and scroll state across lives or focus changes in one egui context.
    epoch: u64,
    modal_scope: Option<Scope>,
    focused: bool,
    pending_cue: Option<Cue>,
    notice: Notice,
}

#[derive(Default)]
enum Notice {
    #[default]
    None,
    NotSent,
    ChatSent,
    AwaitSuccessor {
        retry_at: f64,
    },
}

impl Notice {
    fn awaiting(&self, now: f64) -> bool {
        matches!(self, Self::AwaitSuccessor { retry_at } if now < *retry_at)
    }

    fn text(&self, now: f64) -> Option<&'static str> {
        Some(match self {
            Self::None => return None,
            Self::NotSent => "请求未发送，请重试。",
            Self::ChatSent => "请在行动记录中查看服务器回显。",
            Self::AwaitSuccessor { .. } if self.awaiting(now) => "等待服务器确认下一代…",
            Self::AwaitSuccessor { .. } => "尚未收到确认，可再次点击创建下一代角色。",
        })
    }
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

/// Check identity and input scope for every one-shot action including exit.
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
            hud.notice = Notice::NotSent;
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
    /// Modal panels consume the final batch too. During play use consumes for pointer hits.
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
    pub fn tutorial_complete(&self) -> bool {
        self.goals.complete()
    }

    fn edit_id(&self) -> Id {
        Id::unique(("exa-chat", self.epoch))
    }

    fn forget_edit(&self, ctx: &Context) {
        let id = self.edit_id();
        ctx.memory_mut(|m| m.surrender_focus(id));
        TextEdit::store_state(ctx, id, Default::default());
    }

    /// Call before dispatch and on blur or session changes. Apply Some immediately with set_ui.
    pub fn sync(
        &mut self,
        ctx: &Context,
        frame: &Frame<'_>,
        focused: bool,
    ) -> Option<controller::Ui> {
        let owner = identity(frame);
        if !focused || !utility::eligible(frame) {
            self.goals.daylight = Default::default();
        }
        let stale = self.modal_scope.is_some_and(|scope| scope != frame.scope);
        if self.owner != owner
            || self.focused != focused
            || frame.seat_pending && self.journal.is_open()
            || stale
        {
            let close = self.journal.is_open() && owner.is_some();
            self.forget_edit(ctx);
            *self = Self {
                pit_until: (self.owner == owner).then_some(self.pit_until).flatten(),
                // Focus and panel changes discard input, but keep this character's progress.
                goals: if self.owner == owner {
                    std::mem::take(&mut self.goals)
                } else {
                    Default::default()
                },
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

    /// Use StartCommand scope or the drawn inventory button scope. Suppress text from the opening key.
    pub fn open(&mut self, frame: &Frame<'_>, scope: Scope, how: Open) -> Option<controller::Ui> {
        if !self.focused
            || self.owner.is_none()
            || self.owner != identity(frame)
            || frame.scope != scope
            || frame.world.dead()
            || frame.seat_pending
            || self.journal.is_open()
            || how == Open::Slash && frame.demo
        {
            return None;
        }
        self.journal.start();
        self.pending_cue = Some(Cue::Click);
        if how == Open::Slash {
            self.journal.draft = "/".into();
        }
        Some(controller::Ui {
            panel: Panel::Journal,
            focus: if frame.demo { Focus::None } else { Focus::Chat },
            ..Default::default()
        })
    }

    /// Feed events individually with egui logical coordinates. Pass None while the pointer is captured.
    pub fn consumes(&self, pointer: Option<Pos2>) -> bool {
        self.journal.is_open()
            || self.owner.is_some_and(|o| o.dead)
            || pointer.is_some_and(|p| self.regions.iter().any(|r| r.contains(p)))
    }

    /// Refresh Frame after syncing input ownership. Supply only events for the current UI.
    pub fn begin<'a, 'w>(
        &'a mut self,
        ctx: &Context,
        frame: &'a Frame<'w>,
        raw: &mut RawInput,
        mut view: View<'a>,
    ) -> Pass<'a, 'w> {
        let previous = self.epoch;
        let close = self.sync(ctx, frame, raw.focused);
        if previous != self.epoch || !raw.focused {
            raw.events.clear();
        }
        self.regions.clear();
        // Actors obscure captions, including separate build and frontier prompts.
        // The renderer still uses the original placement face and its blockers.
        if view.actor.is_some() {
            view.hint = None;
            view.utility = None;
            view.block = None;
            view.target = None;
        }
        if let Some(Target::Equipment { id, revision }) = view.target {
            if !frame
                .world
                .terrain
                .equipment
                .get(&id)
                .is_some_and(|d| d.id == id && d.revision == revision)
            {
                view.target = None;
            }
        }
        // Reject stale surface data for both the card and the crosshair.
        view.block = view
            .block
            .filter(|hit| frame.world.terrain.get(hit.cell) == hit.block);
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
    /// Draw on each pass. Some reserves space for game panels below health warnings.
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
            let in_panel = self.hud.journal.is_open() || self.view.panel != Panel::None;
            if first {
                self.hud
                    .feedback
                    .update(self.frame, self.now, in_panel, &self.view);
                if utility::eligible(self.frame) {
                    self.hud.goals.observe(
                        self.frame,
                        self.view.panel,
                        self.view.settings.survival_tutorial_complete,
                    );
                    if !in_panel {
                        self.hud.goals.shortcut(ui);
                    }
                }
            }
            if in_panel {
                let body = self.banner(ui);
                if !self.hud.journal.is_open() {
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
        out.cue = hud.pending_cue.take().filter(|_| sound);
        let Some(click) = self.click else {
            return out;
        };
        ctx.request_repaint();
        let action = match click {
            Click::Close | Click::Back => {
                hud.forget_edit(ctx);
                hud.journal.close();
                hud.modal_scope = None;
                hud.notice = Notice::None;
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
                hud.notice = Notice::ChatSent;
                Some(Action::Chat(text))
            }
            Click::Successor => {
                hud.notice = Notice::AwaitSuccessor {
                    retry_at: self.now + 3.,
                };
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
