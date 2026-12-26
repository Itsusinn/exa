use super::{Action, CommandError, Panel, Subject, Tab, Ticket};
use crate::activation::{Activation, Policy};
use egui::{Event, RawInput, Rect};

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(super) enum Control {
    Close,
    Press(Ticket, Action),
    /// Allow arrow navigation on long pages without binding requests to quest rows.
    Row(u32),
}

#[derive(Default)]
pub(super) struct Controls {
    pub focus: Option<Control>,
    pub hits: Vec<(Control, Rect)>,
    pub reveal: bool,
    pub top: [bool; 2],
    pub offsets: [f32; 2],
    subject: Option<(Subject, Tab)>,
    page: Option<u64>,
    activation: Activation<Control>,
}

#[derive(Default)]
pub(super) struct Drawing {
    pub hits: Vec<(Control, Rect)>,
    pub click: Option<Control>,
    pub offsets: [f32; 2],
}

impl Controls {
    pub fn cycle(&mut self, backwards: bool) {
        let stops = self.hits.iter().map(|(key, _)| key);
        if let Some(next) = crate::focus::next(stops, self.focus.as_ref(), backwards) {
            self.focus = Some(*next);
            self.reveal = true;
            if matches!(self.activation, Activation::Queued(_)) {
                self.activation = Activation::Conflict;
            }
        }
    }

    pub fn activate(&mut self) {
        // Enter cannot activate previous focus while the pointer holds a different control.
        // Show new focus before confirmation. Scroll hidden controls back into view first.
        if self.reveal
            || !self
                .hits
                .iter()
                .any(|h| Some(h.0) == self.focus && h.1.height() >= 18.)
        {
            self.reveal = true;
        }
        let key = self
            .focus
            .filter(|key| !self.reveal && !matches!(key, Control::Row(_)));
        self.activation.confirm(key);
    }

    pub fn prepare(&mut self, raw: &mut RawInput, panel: &Panel) {
        let current = (panel.subject, panel.tab);
        if self.subject.replace(current) != Some(current) {
            self.top[0] = true;
            // Focus cancel on fuel discard confirmation and discard activation keys from the previous location.
            if matches!(panel.tab, Tab::Confirm(_)) {
                self.focus = panel.actions.iter().find_map(|button| {
                    let action = button.action();
                    (action == Action::Open(Tab::Service))
                        .then_some(Control::Press(button.ticket, action))
                });
            }
        }
        let id = panel.tracking.request_id;
        if self.page.replace(id) != Some(id) {
            self.top[1] = true;
            if matches!(self.focus, Some(Control::Row(_))) {
                self.focus = None;
            }
        }
        raw.events.retain(|event| match event {
            Event::Key { .. } | Event::Text(_) | Event::Ime(_) => false,
            _ => {
                self.activation.pointer(
                    event,
                    &self.hits,
                    Policy::Exclusive {
                        revealing: self.reveal,
                    },
                );
                true
            }
        });
    }

    pub fn finish(&mut self, draw: Drawing) -> Result<Option<Control>, CommandError> {
        self.offsets = draw.offsets;
        self.hits = draw.hits;
        self.top = [false; 2];
        self.reveal = false;
        let exists = |key: &Control| self.hits.iter().any(|h| &h.0 == key);
        self.focus = self.focus.filter(exists);
        let Some(key) = self.activation.finish(draw.click, exists) else {
            return Ok(None);
        };
        if !self.hits.iter().any(|h| h.0 == key && h.1.is_positive()) {
            return Err(CommandError::Stale);
        }
        self.focus = Some(key);
        Ok(Some(key))
    }
}
