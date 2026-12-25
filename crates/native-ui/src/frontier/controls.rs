use super::{Action, CommandError, Panel, Subject, Tab, Ticket};
use egui::{Event, PointerButton, RawInput, Rect};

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
    held: Option<Control>,
    queued: Option<Control>,
    released: bool,
    conflict: bool,
}

#[derive(Default)]
pub(super) struct Drawing {
    pub hits: Vec<(Control, Rect)>,
    pub click: Option<Control>,
    pub offsets: [f32; 2],
}

impl Controls {
    pub fn cycle(&mut self, backwards: bool) {
        let n = self.hits.len();
        if n == 0 {
            return;
        }
        let old = self.hits.iter().position(|h| self.focus == Some(h.0));
        let i = if backwards {
            (old.unwrap_or(0) + n - 1) % n
        } else {
            old.map_or(0, |i| (i + 1) % n)
        };
        self.focus = Some(self.hits[i].0);
        self.reveal = true;
        self.conflict |= self.queued.is_some();
    }

    pub fn activate(&mut self) {
        // Enter cannot activate previous focus while the pointer holds a different control.
        self.conflict |= self.held.is_some();
        // Show new focus before confirmation. Scroll hidden controls back into view first.
        if self.reveal
            || !self
                .hits
                .iter()
                .any(|h| Some(h.0) == self.focus && h.1.height() >= 18.)
        {
            self.reveal = true;
        } else if !matches!(self.focus, Some(Control::Row(_))) {
            self.queued = self.focus;
        }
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
            Event::PointerButton {
                button: PointerButton::Primary,
                pos,
                pressed,
                ..
            } => {
                self.conflict |= self.queued.is_some() || self.reveal;
                if *pressed {
                    self.conflict |= self.released;
                    self.held = self.hits.iter().find(|h| h.1.contains(*pos)).map(|h| h.0);
                } else {
                    self.released = true;
                }
                true
            }
            Event::PointerGone => {
                self.held = None;
                true
            }
            _ => true,
        });
    }

    pub fn finish(&mut self, draw: Drawing) -> Result<Option<Control>, CommandError> {
        self.offsets = draw.offsets;
        self.hits = draw.hits;
        self.top = [false; 2];
        self.reveal = false;
        let queued = self.queued.take();
        let held = self.held;
        if std::mem::take(&mut self.released) || queued.is_some() {
            self.held = None;
        }
        let exists = |key| self.hits.iter().any(|h| h.0 == key);
        self.focus = self.focus.filter(|&key| exists(key));
        self.held = self.held.filter(|&key| exists(key));
        if std::mem::take(&mut self.conflict) {
            self.held = None;
            return Ok(None);
        }
        let click = draw.click.filter(|&key| held == Some(key));
        let Some(key) = queued.or(click) else {
            return Ok(None);
        };
        if !self.hits.iter().any(|h| h.0 == key && h.1.is_positive()) {
            return Err(CommandError::Stale);
        }
        self.focus = Some(key);
        Ok(Some(key))
    }
}
