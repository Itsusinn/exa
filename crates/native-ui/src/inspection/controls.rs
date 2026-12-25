use super::{theme, Action};
use egui::{vec2, Event, Key, PointerButton, RawInput, Rect, Response, Stroke, Ui};

#[derive(Clone, Debug, PartialEq)]
pub(super) enum Button<T> {
    Close,
    Details,
    Number,
    Process(&'static str, Action),
    Extra(T),
}

pub(super) struct Controls<T> {
    pub focus: Option<Button<T>>,
    pub hits: Vec<(Button<T>, Rect)>,
    pub reveal: bool,
    pub offset: f32,
    pub jump: Option<f32>,
    height: f32,
    restore_offset: bool,
    pending_cycle: Option<bool>,
    held: Option<Button<T>>,
    queued: Option<Button<T>>,
    released: bool,
    conflict: bool,
}

impl<T> Default for Controls<T> {
    fn default() -> Self {
        Self {
            focus: None,
            hits: Vec::new(),
            reveal: false,
            offset: 0.,
            jump: Some(0.),
            height: 0.,
            restore_offset: false,
            pending_cycle: None,
            held: None,
            queued: None,
            released: false,
            conflict: false,
        }
    }
}

impl<T: Clone + PartialEq> Controls<T> {
    // Record displayed navigation only. Dropped frames cannot restore presses, releases or pending activations.
    pub fn navigation(&self) -> Self {
        Self {
            focus: self.focus.clone(),
            hits: self.hits.clone(),
            offset: self.offset,
            height: self.height,
            reveal: self.reveal,
            jump: None,
            restore_offset: true,
            ..Self::default()
        }
    }

    pub fn rebind(&mut self) {
        self.held = None;
        self.queued = None;
        self.pending_cycle = None;
        self.hits.clear();
    }

    pub fn invalidate(&mut self) {
        self.rebind();
        if !matches!(self.focus, Some(Button::Details | Button::Close)) {
            self.focus = None;
        }
    }

    pub fn cycle(&mut self, backwards: bool) {
        let n = self.hits.len();
        if n == 0 {
            // Numeric focus invalidates the previous scope. Defer Tab until controls are laid out.
            if self.focus.is_some() {
                self.pending_cycle = Some(backwards);
            }
            return;
        }
        self.conflict |= self.queued.is_some() || self.held.is_some();
        let i = self
            .hits
            .iter()
            .position(|h| Some(&h.0) == self.focus.as_ref());
        let next = if backwards {
            (i.unwrap_or(0) + n - 1) % n
        } else {
            i.map_or(0, |i| (i + 1) % n)
        };
        self.focus = Some(self.hits[next].0.clone());
        self.reveal = true;
    }

    pub fn page(&mut self, backwards: bool) {
        let step = (self.height - 40.).max(self.height * 0.65);
        let delta = if backwards { -step } else { step };
        self.jump = Some((self.jump.unwrap_or(self.offset) + delta).max(0.));
        self.reveal = false;
        self.conflict |= self.queued.is_some() || self.held.is_some();
    }

    pub fn activate(&mut self) {
        self.conflict |= self.held.is_some();
        if self.focus.is_none() || self.jump.is_some() || self.reveal {
            return;
        }
        if let Some((key, _)) = self
            .hits
            .iter()
            .find(|(key, rect)| rect.height() >= 18. && Some(key) == self.focus.as_ref())
        {
            self.queued = Some(key.clone());
        } else {
            self.reveal = true;
        }
    }

    pub fn prepare(&mut self, raw: &mut RawInput, editing: bool) {
        if std::mem::take(&mut self.restore_offset) {
            self.jump.get_or_insert(self.offset);
        }
        raw.events.retain(|e| match e {
            Event::Key { key, .. } => {
                editing
                    && !matches!(
                        key,
                        Key::Enter | Key::Tab | Key::PageDown | Key::PageUp | Key::Escape
                    )
            }
            Event::Text(_) | Event::Paste(_) | Event::Ime(_) => editing && !self.reveal,
            Event::PointerGone => {
                self.held = None;
                true
            }
            Event::PointerButton {
                button: PointerButton::Primary,
                pressed,
                pos,
                ..
            } => {
                self.conflict |= self.queued.is_some() || self.reveal;
                if *pressed {
                    self.conflict |= self.released;
                    self.held = self
                        .hits
                        .iter()
                        .find(|h| h.1.contains(*pos))
                        .map(|h| h.0.clone());
                } else {
                    self.released = true;
                }
                true
            }
            _ => true,
        });
    }

    pub fn finish(&mut self, draw: Drawing<T>) -> Option<Button<T>> {
        self.hits = draw.hits;
        self.offset = draw.offset;
        self.height = draw.height;
        self.jump = None;
        self.reveal = false;
        let exists = |key: &Button<T>| self.hits.iter().any(|h| &h.0 == key);
        // Text focus changes scope. Restore only navigation highlights without reconstructing pressed actions.
        self.focus = self.focus.take().and_then(|old| {
            if let Button::Process(label, _) = old {
                self.hits
                    .iter()
                    .find(|h| matches!(h.0, Button::Process(name, _) if name == label))
                    .map(|h| h.0.clone())
            } else {
                exists(&old).then_some(old)
            }
        });
        let mut choice = self.queued.take();
        if std::mem::take(&mut self.released) {
            let held = self.held.take();
            choice = draw.click.filter(|b| Some(b) == held.as_ref());
        }
        self.held = self.held.take().filter(exists);
        if let Some(backwards) = self.pending_cycle.take() {
            self.cycle(backwards);
        }
        if std::mem::take(&mut self.conflict) {
            self.held = None;
            return None;
        }
        let key = choice.filter(|b| self.hits.iter().any(|h| &h.0 == b && h.1.is_positive()))?;
        self.focus = Some(key.clone());
        Some(key)
    }
}

pub(super) struct Drawing<T> {
    pub hits: Vec<(Button<T>, Rect)>,
    pub click: Option<Button<T>>,
    pub number: Option<String>,
    pub offset: f32,
    pub height: f32,
}

impl<T: Clone + PartialEq> Drawing<T> {
    pub fn record(&mut self, ui: &Ui, response: Response, key: Button<T>, c: &Controls<T>) {
        let rect = response.rect.intersect(ui.clip_rect());
        if c.focus.as_ref() == Some(&key) && c.reveal {
            response.scroll_to_me(None);
        }
        if response.clicked_by(PointerButton::Primary)
            && response
                .interact_pointer_pos()
                .is_some_and(|p| rect.contains(p))
        {
            self.click = Some(key.clone());
        }
        self.hits.push((key, rect));
    }

    pub fn button(&mut self, ui: &mut Ui, c: &Controls<T>, label: &str, key: Option<Button<T>>) {
        let mut button = egui::Button::new(label).wrap().min_size(vec2(0., 36.));
        if key.is_some() && key == c.focus {
            button = button.stroke(Stroke::new(2., theme::ACCENT));
        }
        let response = ui.add_enabled(key.is_some(), button);
        if let Some(key) = key {
            self.record(ui, response, key, c);
        }
    }

    pub fn process(
        &mut self,
        ui: &mut Ui,
        c: &Controls<T>,
        label: &'static str,
        action: Option<Action>,
    ) {
        self.button(ui, c, label, action.map(|a| Button::Process(label, a)));
    }
}
