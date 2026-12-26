//! Keep one vehicle and resident state per controller. Observe after ticks even when hidden.
//! Begin once, allow multiple show passes and submit the original button after finish without reselecting.
use crate::theme;
use egui::{Context, RawInput, Rect, Ui};
use exa_client_runtime::{
    audio::Cue,
    controller::{self, Effects, Intent},
    frontier::{self, Action, Feedback, Panel, Status, Subject, Tab, Ticket},
    input::{self, Direction, Focus, Panel as Screen},
    CommandError, Controller, Frame, Scope,
};

mod controls;
mod layout;
#[cfg(test)]
mod tests;

use controls::{Control, Controls, Drawing};

#[derive(Default)]
pub struct Frontier {
    model: frontier::Frontier,
    controls: Controls,
    scope: Option<Scope>,
    seat_pending: bool,
    closing: Option<Scope>,
    serial: u64,
    notice: Option<&'static str>,
}

#[must_use]
pub struct Output {
    pub scope: Scope,
    pub ui: Option<controller::Ui>,
    pub cue: Option<Cue>,
    pub request: Option<Request>,
    pub error: Option<CommandError>,
    pub consumed: bool,
}

/// Includes local navigation. Consume or discard each noncopyable action at frame end.
#[must_use]
pub struct Request {
    serial: u64,
    scope: Scope,
    ticket: Ticket,
    action: Action,
}

impl Request {
    pub fn action(&self) -> Action {
        self.action
    }

    pub fn dispatch(self, page: &mut Frontier, game: &mut Controller) -> Effects<'static> {
        if page.serial != self.serial
            || page.scope != Some(self.scope)
            || game.frame().scope != self.scope
        {
            return Effects {
                dispatch: Some(Err(CommandError::Stale)),
                ..Default::default()
            };
        }
        let result = page.model.press(game, self.ticket);
        if let Some(sent) = &result.dispatch {
            let tracking = matches!(self.action, Action::First(_) | Action::Next(_));
            page.controls.top[usize::from(tracking)] = true;
            if matches!(sent, Err(CommandError::Stale)) {
                page.expired();
            }
        }
        result
    }
}

#[must_use]
pub struct Pass<'a> {
    page: &'a mut Frontier,
    scope: Scope,
    panel: Option<Panel>,
    sound: bool,
    drawn: Option<Drawing>,
}

impl Frontier {
    pub fn ui() -> controller::Ui {
        controller::Ui {
            panel: Screen::Frontier,
            focus: Focus::Control,
            ..Default::default()
        }
    }

    /// The sole consumer records channel state before freeing unread slots for future requests.
    pub fn observe(&mut self, game: &mut Controller) {
        self.serial = self.serial.wrapping_add(1);
        self.model.observe(game);
        let events = self.model.take_events();
        self.controls.top[0] |= events.vehicle.is_some() || events.resident.is_some();
        self.controls.top[1] |= events.page.is_some();
    }

    pub fn feedback(&self) -> &Feedback {
        self.model.feedback()
    }

    /// Dismiss locally on blur, navigation or session end without ending inspection or dialogue.
    pub fn reset(&mut self) {
        self.model.close();
        self.controls = Controls::default();
        self.scope = None;
        self.closing = None;
        self.notice = None;
    }

    pub fn intent(&mut self, intent: &Intent<'_>) -> bool {
        use input::Command as Key;
        if intent.inventory.is_some() {
            return false;
        }
        // Accept local dismissal through scope changes caused by sending or settling seat requests.
        if intent.command == Key::Close(Screen::Frontier) {
            self.closing = Some(intent.scope);
            return true;
        }
        if self.scope != Some(intent.scope) {
            return false;
        }
        match intent.command {
            Key::Cycle { backwards } => self.controls.cycle(backwards),
            Key::Navigate(d) => self
                .controls
                .cycle(matches!(d, Direction::Up | Direction::Left)),
            Key::Activate => self.controls.activate(),
            _ => return false,
        }
        true
    }

    fn expired(&mut self) {
        self.notice = Some("请求未发送，请重新核对目标和物品。");
        self.controls.top[0] = true;
    }

    /// Call set_ui before supplying the current Frame. Freeze model updates until finish.
    pub fn begin(&mut self, frame: &Frame<'_>, raw: &mut RawInput, ui_sound: bool) -> Pass<'_> {
        self.serial = self.serial.wrapping_add(1);
        let scope = frame.scope;
        let changed = self.scope != Some(scope);
        let transition = self.seat_pending != frame.seat_pending;
        let available = raw.focused && (!changed || self.scope.is_none() || transition);
        let panel = available.then(|| self.model.panel(frame)).flatten();
        if changed || panel.is_none() {
            raw.events.clear();
            self.controls = Controls::default();
            self.notice = None;
        }
        self.scope = Some(scope);
        self.seat_pending = frame.seat_pending;
        if let Some(view) = &panel {
            self.controls.prepare(raw, view);
        }
        Pass {
            page: self,
            scope,
            panel,
            sound: ui_sound,
            drawn: None,
        }
    }
}

impl Pass<'_> {
    pub fn show(&mut self, ui: &mut Ui, area: Rect) {
        let Some(panel) = &self.panel else { return };
        let rect = area.intersect(ui.clip_rect());
        if !rect.is_positive() {
            self.drawn = None;
            return;
        }
        let mut draw = Drawing::default();
        draw.layout(ui, rect, self.page, panel);
        if let Some(first) = &self.drawn {
            draw.click = first.click;
        }
        self.drawn = Some(draw);
    }

    pub fn finish(self, ctx: &Context) -> Output {
        let page = self.page;
        let mut out = Output {
            scope: self.scope,
            ui: None,
            cue: None,
            request: None,
            error: None,
            consumed: true,
        };
        if self.panel.is_none() {
            page.reset();
            out.ui = Some(controller::Ui::default());
            out.error = Some(CommandError::Unavailable);
            return out;
        }
        let choice = if page.closing.take() == Some(self.scope) {
            Control::Close
        } else if let Some(draw) = self.drawn {
            match page.controls.finish(draw) {
                Ok(Some(button)) => button,
                Ok(None) => return out,
                Err(error) => {
                    page.expired();
                    out.error = Some(error);
                    ctx.request_repaint();
                    return out;
                }
            }
        } else {
            page.controls = Controls::default();
            return out;
        };
        match choice {
            Control::Close => {
                page.reset();
                out.ui = Some(controller::Ui::default());
            }
            Control::Press(ticket, action) => {
                page.notice = None;
                out.request = Some(Request {
                    serial: page.serial,
                    scope: self.scope,
                    ticket,
                    action,
                });
            }
            Control::Row(_) => return out,
        }
        ctx.request_repaint();
        out.cue = self.sound.then_some(Cue::Click);
        out
    }
}
