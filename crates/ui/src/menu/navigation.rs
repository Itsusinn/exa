use egui::{Context, Event, Id, Key, RawInput, Rect, Response};
use exa_client_runtime::input::{Focus, Panel};

#[derive(Clone, Copy)]
pub(super) struct Row {
    pub id: Id,
    pub rect: Rect,
    pub label: &'static str,
    pub text: bool,
}

pub(super) struct Navigation {
    pub rows: Vec<Row>,
    pub target: Option<usize>,
    pub focus: Focus,
    pub viewport: Rect,
    pub footer: Rect,
    pub offset: f32,
    pub max_offset: f32,
    pub page_offset: Option<f32>,
    home: usize,
    pause: usize,
    pub selected: usize,
}

impl Default for Navigation {
    fn default() -> Self {
        Self {
            rows: Vec::new(),
            target: Some(0),
            focus: Focus::None,
            viewport: Rect::NOTHING,
            footer: Rect::NOTHING,
            offset: 0.,
            max_offset: 0.,
            page_offset: None,
            home: 0,
            pause: 0,
            selected: 0,
        }
    }
}

impl Navigation {
    pub fn enter(&mut self, page: Panel) {
        self.rows.clear();
        self.focus = Focus::None;
        self.offset = 0.;
        self.page_offset = Some(0.);
        self.selected = match page {
            Panel::Home => self.home,
            Panel::Pause => self.pause,
            _ => 0,
        };
        self.target = Some(self.selected);
    }

    /// Page by control order and previously drawn rectangles while preserving horizontal text navigation and IME.
    pub fn keys(&mut self, ctx: &Context, raw: &mut RawInput) -> bool {
        let mut back = false;
        let count = self.rows.len();
        raw.events.retain(|event| {
            let Event::Key {
                key,
                pressed: true,
                repeat,
                modifiers,
                ..
            } = event
            else {
                return true;
            };
            match key {
                Key::Escape => {
                    back |= !repeat;
                    return false;
                }
                Key::Enter | Key::Space if *repeat && self.focus != Focus::Text => return false,
                _ if count == 0 => return true,
                _ => {}
            }
            let index = self.selected.min(count - 1);
            let next = match key {
                Key::ArrowUp | Key::ArrowDown if self.rows[index].text => return true,
                Key::Tab | Key::ArrowUp | Key::ArrowDown => {
                    if *key == Key::ArrowUp || *key == Key::Tab && modifiers.shift {
                        (index + count - 1) % count
                    } else {
                        (index + 1) % count
                    }
                }
                Key::PageUp | Key::PageDown => {
                    let up = *key == Key::PageUp;
                    let delta = (self.viewport.height() - 56.).max(48.);
                    let offset =
                        (self.offset + if up { -delta } else { delta }).clamp(0., self.max_offset);
                    self.page_offset = Some(offset);
                    let visible = self
                        .viewport
                        .translate(egui::vec2(0., offset - self.offset));
                    // Paging is vertical. Pixel snapping can move a row's left edge
                    // outside a fractional viewport and hide every paging target.
                    let fits = |row: &Row| {
                        row.rect.top() >= visible.top() - 0.5
                            && row.rect.bottom() <= visible.bottom() + 0.5
                    };
                    if up && offset > 0. {
                        self.rows.iter().rposition(fits)
                    } else {
                        self.rows.iter().position(fits)
                    }
                    .unwrap_or(index)
                }
                _ => return true,
            };
            self.selected = next;
            self.target = Some(next);
            ctx.memory_mut(|m| m.request_focus(self.rows[next].id));
            false
        });
        back
    }

    pub fn record(&mut self, label: &'static str, response: &Response, text: bool) {
        let index = self.rows.len();
        self.rows.push(Row {
            label,
            rect: response.rect,
            id: response.id,
            text,
        });
        let jump = self.target == Some(index);
        if response.clicked() && !text || jump && !response.has_focus() {
            response.request_focus();
        }
        if jump || response.gained_focus() {
            response.scroll_to_me(None);
        }
    }

    pub fn finish(&mut self, ctx: &Context, page: Panel) {
        self.target = None;
        self.focus = Focus::None;
        let focused = ctx.memory(|memory| memory.focused());
        if let Some(index) = self.rows.iter().position(|row| Some(row.id) == focused) {
            self.selected = index;
            self.focus = if self.rows[index].text {
                Focus::Text
            } else {
                Focus::Control
            };
            match page {
                Panel::Home => self.home = index,
                Panel::Pause => self.pause = index,
                _ => {}
            }
        }
    }
}
