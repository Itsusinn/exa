use super::{input, theme, Panel};
use crate::activation::{Activation, Policy};
use egui::{
    vec2, Event, Key, PointerButton, RawInput, Rect, Response, RichText, Stroke, StrokeKind, Ui,
};
use input::Direction;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(super) enum Section {
    Inputs,
    Profile,
    Table,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(super) enum Button {
    Field(usize),
    Step(usize, bool),
    Stage(usize, Section),
    Jump(Section),
    Calculate,
    Cancel,
    Save,
    Import,
    Apply,
    Leave(Panel),
}

#[derive(Default)]
pub(super) struct Controls {
    pub hits: Vec<(Button, Rect)>,
    pub focus: Option<Button>,
    pub offset: f32,
    height: f32,
    change: Option<f32>,
    pub section: Option<Section>,
    activation: Activation<Button>,
    reveal: bool,
}

impl Controls {
    pub fn disarm(&mut self) {
        self.activation = Activation::Idle;
    }

    pub fn invalidate_apply(&mut self) {
        if matches!(
            self.activation,
            Activation::Held(Button::Apply)
                | Activation::Queued(Button::Apply)
                | Activation::Released(Some(Button::Apply))
        ) {
            self.disarm();
        }
    }

    pub fn jump(&mut self, section: Section) {
        self.section = Some(section);
        self.reveal = false;
    }

    fn cycle(&mut self, backwards: bool) {
        let stops = self
            .hits
            .iter()
            .map(|(key, _)| key)
            .filter(|b| !matches!(b, Button::Step(..)));
        if let Some(next) = crate::focus::next(stops, self.focus.as_ref(), backwards) {
            self.focus = Some(*next);
            self.reveal = true;
        }
    }

    pub fn intent(&mut self, intent: input::Command<'_>) -> bool {
        use input::Command as Cmd;
        if matches!(self.activation, Activation::Queued(Button::Leave(_))) {
            return true;
        }
        match intent {
            Cmd::Cycle { backwards } => self.cycle(backwards),
            Cmd::Page { backwards } => {
                let step = (self.height - 36.).max(self.height * 0.6);
                let delta = if backwards { -step } else { step };
                self.change = Some((self.change.unwrap_or(self.offset) + delta).max(0.));
                self.reveal = false;
            }
            Cmd::Navigate(dir @ (Direction::Down | Direction::Up)) => {
                let up = dir == Direction::Up;
                match self.focus {
                    Some(Button::Stage(i, section)) => {
                        let next = if up { i.saturating_sub(1) } else { i + 1 };
                        let b = Button::Stage(next, section);
                        if self.hits.iter().any(|h| h.0 == b) {
                            self.focus = Some(b);
                            self.activation = Activation::Queued(b);
                            self.reveal = true;
                        }
                    }
                    Some(Button::Field(i)) => {
                        if self
                            .hits
                            .iter()
                            .any(|h| h.0 == Button::Field(i) && h.1.is_positive())
                        {
                            self.activation = Activation::Queued(Button::Step(i, up));
                        } else {
                            self.reveal = true;
                        }
                    }
                    _ => self.cycle(up),
                }
            }
            Cmd::Activate => {
                if matches!(self.focus, Some(Button::Field(_))) {
                    self.cycle(false);
                } else if let Some(key) = self
                    .focus
                    .filter(|key| self.hits.iter().any(|h| &h.0 == key && h.1.is_positive()))
                {
                    self.activation = Activation::Queued(key);
                } else {
                    self.reveal = true;
                }
            }
            Cmd::Close(Panel::Design) => {
                self.activation = Activation::Queued(Button::Leave(Panel::None))
            }
            Cmd::Open(Panel::Inventory) => {
                self.activation = Activation::Queued(Button::Leave(Panel::Inventory))
            }
            _ => return false,
        }
        true
    }

    pub fn input(&mut self, raw: &mut RawInput) {
        raw.events.retain(|event| match event {
            Event::Key {
                key:
                    Key::F6
                    | Key::Tab
                    | Key::Escape
                    | Key::PageUp
                    | Key::PageDown
                    | Key::Enter
                    | Key::Space
                    | Key::ArrowUp
                    | Key::ArrowDown,
                ..
            } => false,
            _ => {
                self.activation
                    .pointer(event, &self.hits, Policy::KeyboardFirst);
                true
            }
        });
    }

    pub fn finish(&mut self, draw: Drawing) -> Option<Button> {
        self.hits = draw.hits;
        self.offset = draw.offset;
        self.height = draw.height;
        self.change = None;
        self.section = None;
        let enabled = |b: &Button| self.hits.iter().any(|h| h.0 == *b);
        let next = self
            .activation
            .finish(draw.click, |key| !draw.changed && enabled(key));
        let next = next.filter(|b| matches!(b, Button::Leave(_)) || !draw.changed && enabled(b));
        let focus = if self.reveal {
            self.focus
        } else {
            draw.edit.or(self.focus)
        };
        self.focus = next
            .map(|b| match b {
                Button::Step(i, _) => Button::Field(i),
                _ => b,
            })
            .or(focus)
            .filter(enabled);
        self.reveal = matches!(next, Some(Button::Step(..)));
        next
    }
}

#[derive(Default)]
pub(super) struct Drawing {
    pub click: Option<Button>,
    pub changed: bool,
    pub height: f32,
    pub offset: f32,
    pub change: Option<f32>,
    pub section: Option<Section>,
    hits: Vec<(Button, Rect)>,
    focus: Option<Button>,
    edit: Option<Button>,
    reveal: bool,
}

impl Drawing {
    pub fn new(controls: &Controls) -> Self {
        Self {
            focus: controls.focus,
            reveal: controls.reveal,
            change: controls.change,
            section: controls.section,
            ..Default::default()
        }
    }

    pub fn record(&mut self, ui: &Ui, b: Button, response: Response) {
        let rect = response.rect.intersect(ui.clip_rect());
        self.hits.push((b, rect));
        if self.focus == Some(b) {
            if self.reveal {
                response.request_focus();
                response.scroll_to_me(None);
            }
            ui.painter().rect_stroke(
                response.rect,
                3,
                Stroke::new(2., theme::PAPER),
                StrokeKind::Inside,
            );
        }
        if matches!(b, Button::Field(_)) {
            if response.has_focus() {
                self.edit = Some(b);
            }
            self.changed |= response.changed();
        }
        if response.clicked_by(PointerButton::Primary)
            && response
                .interact_pointer_pos()
                .is_some_and(|p| rect.contains(p))
        {
            self.click = Some(b);
        }
    }

    pub fn button(&mut self, ui: &mut Ui, text: &str, b: Button, enabled: bool) {
        let mut label = RichText::new(text);
        let primary = b == Button::Calculate && enabled;
        if primary {
            label = label.color(theme::INK);
        } else if b == Button::Cancel && enabled {
            label = label.color(theme::DANGER);
        }
        let mut button = egui::Button::new(label).wrap().min_size(vec2(34., 34.));
        if primary {
            button = button.fill(theme::ACCENT);
        }
        let response = ui.add_enabled(enabled, button);
        if enabled {
            self.record(ui, b, response);
        }
    }

    pub fn anchor(&self, ui: &Ui, section: Section) {
        if self.section == Some(section) {
            ui.scroll_to_cursor(Some(egui::Align::Min));
        }
    }
}
