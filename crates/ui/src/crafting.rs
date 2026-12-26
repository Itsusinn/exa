//! Call set_ui(Crafting::ui()) on entry and reset on exit or blur.
//! Use Controller::event intents. Begin once, allow repeated show and submit once after finish.
use crate::theme;
use egui::{Context, RawInput, Rect, Ui};
use exa_client_runtime::{
    audio::Cue,
    controller::{self, Effects, Intent},
    crafting::{Action, CraftFailure, Event, Recipe, View},
    input::{self, Direction, Focus, Panel},
    Command, CommandError, Controller, Flow, Frame, Scope,
};
use exa_protocol::{RecipeOperation, RecipeOutput};

mod batch;
mod browser;
mod controls;
mod details;
#[cfg(test)]
mod tests;

use batch::{Batch, Series};
use browser::Category;
use controls::{Controls, Drawing};
pub(crate) use details::{job_label, retry};

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
enum Tab {
    #[default]
    Make,
    Dismantle,
    Repair,
    Skills,
}

impl Tab {
    fn of(row: &Recipe) -> Self {
        match row.operation {
            RecipeOperation::Craft { .. } => Self::Make,
            RecipeOperation::Dismantle { .. } => Self::Dismantle,
            RecipeOperation::Repair { .. } => Self::Repair,
        }
    }

    fn name(self) -> &'static str {
        match self {
            Self::Make => "制作",
            Self::Dismantle => "拆解",
            Self::Repair => "修理",
            Self::Skills => "职业与技能",
        }
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum Button {
    Leave(Panel),
    Tab(Tab),
    Search,
    Filter(Category),
    Reset,
    Row(usize),
    More,
    Less,
    Again(usize, Action),
    Stop,
    List,
    Target(u8, Action),
    Choose(Action),
    Undo,
    Prepare(Action),
    Clear(Action),
    Confirm(Action),
    Cancel(Action),
}

#[derive(Default)]
pub struct Crafting {
    epoch: u64,
    frame: u64,
    owner: Option<crate::hud::Identity>,
    goal: Option<&'static str>,
    query: String,
    category: Category,
    extra: u8,
    batch: Option<Batch>,
    last_make: Option<usize>,
    scope: Option<Scope>,
    tab: Tab,
    row: Option<usize>,
    target: Option<(u8, Action)>,
    profession: Option<Action>,
    prepared: Option<Action>,
    controls: Controls,
    notice: String,
    job: Option<(u64, String)>,
}

#[must_use]
pub struct Output {
    pub scope: Scope,
    pub ui: Option<controller::Ui>,
    /// Open command input via Hud::open with the original scope and sync the returned Ui.
    pub slash: Option<Scope>,
    pub cue: Option<Cue>,
    pub request: Option<Request>,
    pub error: Option<CommandError>,
    pub consumed: bool,
}

#[must_use]
pub struct Request {
    series: Option<Series>,
    frame: u64,
    epoch: u64,
    scope: Scope,
    action: Action,
}

impl Request {
    pub fn action(&self) -> Action {
        self.action
    }

    /// Consume after run_with. Display specific rejection reasons on the next draw.
    pub fn dispatch(self, page: &mut Crafting, game: &mut Controller) -> Effects<'static> {
        if page.frame != self.frame
            || page.epoch != self.epoch
            || page.scope != Some(self.scope)
            || game.frame().scope != self.scope
        {
            return Effects {
                dispatch: Some(Err(CommandError::Stale)),
                ..Default::default()
            };
        }
        page.frame = page.frame.wrapping_add(1);
        let mut result = game.dispatch(self.scope, Command::Craft(self.action));
        if let Some(mut series) = self.series {
            if series.submitted > 0 && matches!(result.dispatch, Some(Ok(()))) {
                // Only the local Prepare has run. Read the newly issued Start ticket now.
                let state = game.craft_state();
                let selection = state.selection.filter(|s| {
                    s.target_slot.is_none()
                        && game
                            .craft_catalog()
                            .ok()
                            .and_then(|rows| rows.get(series.row))
                            .is_some_and(|row| {
                                row.id == s.recipe_id && row.prepare == Some(self.action)
                            })
                });
                if let Some(ticket) = selection {
                    result = game.dispatch(self.scope, Command::Craft(ticket.start));
                } else {
                    result.dispatch = Some(Err(CommandError::Stale));
                }
            }
            if matches!(result.dispatch, Some(Ok(()))) {
                page.last_make = Some(series.row);
                series.submitted += 1;
                if series.total > 1 {
                    page.batch = game
                        .craft_state()
                        .pending_id
                        .map(|request| Batch { series, request });
                }
            }
        }
        if let Some(Err(error)) = &result.dispatch {
            page.notice = match error {
                CommandError::Craft(CraftFailure::Transport(_)) => {
                    "未发送 · 检查连接后重试。".into()
                }
                CommandError::Craft(reason) => format!("未发送 · {reason}"),
                _ => "未发送 · 操作已失效，请重新核对。".into(),
            };
            page.controls.top(false);
        }
        result
    }
}

struct Book<'a> {
    frame: Frame<'a>,
    state: View<'a>,
    rows: &'a [Recipe],
}

#[must_use]
pub struct Pass<'a> {
    page: &'a mut Crafting,
    book: Book<'a>,
    sound: bool,
    close: bool,
    drawn: Option<Drawing>,
}

impl Crafting {
    pub fn ui() -> controller::Ui {
        controller::Ui {
            panel: Panel::Craft,
            focus: Focus::Control,
            ..Default::default()
        }
    }

    pub fn editing(&self) -> bool {
        self.controls.editing
    }

    /// Preserve navigation only. Never restore an action, a confirmation or a batch.
    pub fn reset(&mut self) {
        *self = Self {
            epoch: self.epoch.wrapping_add(1),
            owner: self.owner,
            goal: self.goal,
            tab: self.tab,
            row: self.row,
            query: std::mem::take(&mut self.query),
            category: self.category,
            last_make: self.last_make,
            controls: self.controls.navigation(),
            ..Default::default()
        };
    }

    /// Feed crafting events individually without replaying other panels or inventory-handled intents.
    pub fn intent(&mut self, intent: &Intent<'_>) -> bool {
        use input::Command as Key;
        if self.editing() || intent.inventory.is_some() || self.scope != Some(intent.scope) {
            return false;
        }
        let c = &mut self.controls;
        match intent.command {
            Key::Cycle { backwards } => c.cycle(backwards),
            Key::Navigate(direction) => {
                c.cycle(matches!(direction, Direction::Left | Direction::Up))
            }
            Key::Page { backwards } => c.page(backwards),
            Key::Activate => c.activate(),
            Key::Open(Panel::Inventory) => c.leave(Panel::Inventory),
            Key::Close(Panel::Craft) => c.leave(Panel::None),
            Key::StartCommand => c.leave(Panel::Journal),
            _ => return false,
        }
        true
    }

    /// On the crafting page call set_ui before reading its scope.
    pub fn begin<'a>(
        &'a mut self,
        game: &'a Controller,
        raw: &mut RawInput,
        ui_sound: bool,
    ) -> Pass<'a> {
        self.begin_with_tutorial(game, raw, ui_sound, false)
    }

    pub fn begin_with_tutorial<'a>(
        &'a mut self,
        game: &'a Controller,
        raw: &mut RawInput,
        ui_sound: bool,
        learned: bool,
    ) -> Pass<'a> {
        let frame = game.frame();
        let state = game.craft_state();
        let rows = game.craft_catalog().unwrap_or_default();
        let owner = crate::hud::identity(&frame);
        if owner != self.owner {
            *self = Self {
                owner,
                epoch: self.epoch.wrapping_add(1),
                ..Default::default()
            };
        }
        self.frame = self.frame.wrapping_add(1);
        let close = !raw.focused
            || frame.flow != Flow::World
            || !frame.connected
            || frame.world.dead()
            || frame.seat_pending
            || state.owner.is_none()
            || self.scope.is_some_and(|s| s != frame.scope);
        let book = Book { frame, state, rows };
        let Book { frame, state, .. } = &book;
        if close {
            self.reset();
            raw.events.clear();
        } else {
            let opening = self.scope.replace(frame.scope).is_none();
            if opening {
                raw.events.clear();
                self.controls.restore();
            }
            let ticket = state.selection.as_ref().map(|s| s.start);
            if self.prepared.is_some() && self.prepared != ticket {
                self.expired();
            }
            self.prepared = ticket;
            if let Some(selection) = &state.selection {
                if self
                    .controls
                    .focus
                    .is_some_and(|b| matches!(b, Button::Prepare(_)))
                {
                    self.controls.focus = Some(Button::Clear(selection.clear));
                }
            }
            let active = state.owner.and_then(|o| o.active.as_ref());
            if let Some(job) = active {
                if let Some(index) = rows.iter().position(|r| r.id == job.recipe_id) {
                    if opening && self.row.is_none() {
                        self.browse(Tab::of(&rows[index]), Some(index));
                    }
                    self.job = Some((job.action_id, details::title(frame, &rows[index])));
                }
            }
            if self
                .profession
                .is_some_and(|a| !state.skills.iter().any(|s| s.select == Some(a)))
            {
                self.profession = None;
                self.expired();
            }
            if self.batch.is_none()
                && state.pending_id.is_none()
                && active.is_none()
                && state.selection.is_none()
                && !self.editing()
            {
                self.recommend(&book, learned);
            }
            if self.row.is_none() && self.tab != Tab::Skills {
                self.row = self.visible(&book).first().copied();
                self.controls.list = true;
            }
            if let Some((slot, action)) = self.target {
                let valid = self.row.and_then(|i| rows.get(i)).is_some_and(|r| {
                    r.targets
                        .iter()
                        .any(|t| t.item.slot == slot && t.prepare == Ok(action))
                });
                if !valid {
                    self.target = None;
                    self.expired();
                }
            }
            self.controls.input(raw);
        }
        Pass {
            page: self,
            book,
            sound: ui_sound,
            close,
            drawn: None,
        }
    }

    fn expired(&mut self) {
        self.notice = "物品或角色状态已变化，请重新选择。".into();
        self.controls.top(false);
    }
}

impl Pass<'_> {
    /// Use the HUD rectangle. Each pass collects controls and hits only.
    pub fn show(&mut self, ui: &mut Ui, body: Rect) {
        let rect = body.intersect(ui.clip_rect());
        if self.close || !rect.is_positive() {
            return;
        }
        let mut draw = Drawing::new(self.page);
        // The first pass consumes text and release events. Later passes redo layout only.
        if let Some(first) = &self.drawn {
            draw.query.clone_from(&first.query);
        }
        draw.layout(ui, rect, self.page, &self.book);
        if let Some(first) = &self.drawn {
            draw.click = first.click;
            draw.released |= first.released;
        }
        self.drawn = Some(draw);
    }

    pub fn finish(self, ctx: &Context) -> Output {
        let scope = self.book.state.scope;
        let mut out = Output {
            scope,
            consumed: true,
            ui: None,
            slash: None,
            cue: None,
            request: None,
            error: None,
        };
        if self.close {
            out.ui = Some(controller::Ui::default());
            out.error = Some(CommandError::Unavailable);
            return out;
        }
        let p = self.page;
        let Some(draw) = self.drawn else {
            p.batch = None;
            p.controls = Controls::default();
            return out;
        };
        let changed = p.query != draw.query;
        if changed {
            p.query.clone_from(&draw.query);
        }
        let button = p.controls.finish(draw);
        let button = if changed {
            Button::Filter(p.category)
        } else if let Some(button) = button {
            out.cue = self.sound.then_some(Cue::Click);
            button
        } else {
            if p.editing() {
                p.batch = None;
            } else if !p.controls.pressing() {
                out.request = p.advance(&self.book);
            }
            return out;
        };
        p.batch = None;
        let mut series = None;
        ctx.request_repaint();
        p.notice.clear();
        let clear = self.book.state.selection.as_ref().map(|s| s.clear);
        let action = match button {
            Button::Leave(panel) => {
                if panel == Panel::Journal {
                    out.slash = Some(scope);
                    out.cue = None;
                } else {
                    out.ui = Some(controller::Ui {
                        panel,
                        ..Default::default()
                    });
                }
                p.reset();
                return out;
            }
            Button::Tab(tab) => {
                p.browse(tab, None);
                clear
            }
            Button::Search => {
                p.controls.search_requested = true;
                None
            }
            Button::Reset => {
                p.browse(p.tab, None);
                clear
            }
            Button::Filter(category) => {
                p.row = None;
                p.category = category;
                p.extra = 0;
                p.target = None;
                p.controls.top(true);
                clear
            }
            Button::More => {
                p.extra = (p.extra + 1).min(batch::LIMIT - 1);
                None
            }
            Button::Less => {
                p.extra = p.extra.saturating_sub(1);
                None
            }
            Button::Again(i, action) => {
                p.browse(Tab::Make, Some(i));
                Some(action)
            }
            Button::Stop => {
                p.notice = "已停止后续制作，已提交的行动仍会继续。".into();
                None
            }
            Button::List => {
                p.controls.list = true;
                p.target = None;
                p.controls.top(false);
                clear
            }
            Button::Row(i) => {
                p.row = Some(i);
                p.extra = 0;
                p.target = None;
                p.controls.list = false;
                p.controls.top(false);
                clear
            }
            Button::Target(slot, action) => {
                p.target = Some((slot, action));
                None
            }
            Button::Choose(action) => {
                p.profession = Some(action);
                p.controls.focus = Some(Button::Undo);
                p.controls.top(false);
                None
            }
            Button::Undo => {
                p.profession = None;
                None
            }
            Button::Prepare(action) => {
                p.controls.top(false);
                Some(action)
            }
            Button::Clear(action) => Some(action),
            Button::Cancel(action) | Button::Confirm(action) => {
                if let Some(i) = p.row.filter(|&i| {
                    self.book.rows.get(i).is_some_and(|r| {
                        Tab::of(r) == Tab::Make
                            && self.book.state.selection.as_ref().is_some_and(|s| {
                                s.start == action && s.recipe_id == r.id && s.target_slot.is_none()
                            })
                    })
                }) {
                    series = Some(Series {
                        row: i,
                        total: p.extra + 1,
                        submitted: 0,
                    });
                }
                p.extra = 0;
                p.profession = None;
                p.target = None;
                p.controls.top(false);
                Some(action)
            }
        };
        out.request = action.map(|action| Request {
            epoch: p.epoch,
            frame: p.frame,
            series,
            scope,
            action,
        });
        if action.is_some() {
            p.prepared = None;
        }
        out
    }
}
