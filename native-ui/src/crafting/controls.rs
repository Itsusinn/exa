use super::{details::title, theme, Book, Button, Crafting, Panel, Tab};
use egui::{
    vec2, Event, PointerButton, RawInput, Rect, RichText, ScrollArea, Stroke, Ui, UiBuilder,
};

#[derive(Default)]
pub(super) struct Controls {
    pub focus: Option<Button>,
    pub list: bool,
    pub hits: Vec<(Button, Rect)>,
    pressed: Option<Button>,
    queued: Option<Button>,
    reveal: bool,
    pub offsets: [f32; 2],
    change: [Option<f32>; 2],
    height: f32,
    narrow: bool,
}

impl Controls {
    pub fn cycle(&mut self, backwards: bool) {
        let n = self.hits.len();
        if n == 0 {
            return;
        }
        let current = self.hits.iter().position(|h| Some(h.0) == self.focus);
        let index = if backwards {
            (current.unwrap_or(0) + n - 1) % n
        } else {
            current.map_or(0, |i| (i + 1) % n)
        };
        self.focus = Some(self.hits[index].0);
        self.reveal = true;
    }

    pub fn activate(&mut self) {
        // Paging and scrolling can hide focus. Show the control before allowing confirmation.
        let visible = self
            .hits
            .iter()
            .any(|(key, rect)| Some(*key) == self.focus && rect.is_positive());
        if !visible {
            self.reveal = true;
        } else if self.queued.is_none() {
            self.queued = self.focus;
        }
    }

    pub fn leave(&mut self, panel: Panel) {
        self.queued = Some(Button::Leave(panel));
    }

    pub fn page(&mut self, backwards: bool) {
        let list = if self.narrow {
            self.list
        } else {
            matches!(self.focus, Some(Button::Row(_)))
        };
        let i = usize::from(list);
        let step = (self.height - 36.).max(self.height * 0.6);
        let delta = if backwards { -step } else { step };
        self.change[i] = Some((self.change[i].unwrap_or(self.offsets[i]) + delta).max(0.));
        self.reveal = false;
    }

    pub fn top(&mut self, both: bool) {
        self.change[0] = Some(0.);
        if both {
            self.change[1] = Some(0.);
        }
    }

    pub fn input(&mut self, raw: &mut RawInput) {
        // This page has no text fields. Controller already handles Enter and arrows.
        raw.events.retain(|event| match event {
            Event::Key { .. } | Event::Text(_) | Event::Ime(_) => false,
            Event::PointerButton {
                pos,
                button: PointerButton::Primary,
                pressed: true,
                ..
            } => {
                self.pressed = self.hits.iter().find(|h| h.1.contains(*pos)).map(|h| h.0);
                true
            }
            Event::PointerGone => {
                self.pressed = None;
                true
            }
            _ => true,
        });
    }

    pub fn finish(&mut self, draw: Drawing) -> Option<Button> {
        self.hits = draw.hits;
        self.offsets = draw.offsets;
        self.narrow = draw.narrow;
        self.height = draw.height;
        self.change = [None; 2];
        self.reveal = false;
        let mouse = draw.click.filter(|&b| self.pressed == Some(b));
        if draw.released || self.queued.is_some() {
            self.pressed = None;
        }
        let next = self.queued.take().or(mouse);
        let enabled = |key| self.hits.iter().any(|h| h.0 == key);
        self.focus = next.or(self.focus).filter(|&b| enabled(b));
        next.filter(|&b| matches!(b, Button::Leave(_)) || enabled(b))
    }
}

#[derive(Default)]
pub(super) struct Drawing {
    pub click: Option<Button>,
    hits: Vec<(Button, Rect)>,
    focus: Option<Button>,
    reveal: bool,
    released: bool,
    narrow: bool,
    height: f32,
    offsets: [f32; 2],
}

impl Drawing {
    pub fn new(page: &Crafting) -> Self {
        Self {
            focus: page.controls.focus,
            reveal: page.controls.reveal,
            offsets: page.controls.offsets,
            ..Default::default()
        }
    }

    pub fn button(
        &mut self,
        ui: &mut Ui,
        text: &str,
        key: Option<Button>,
        selected: bool,
    ) -> egui::Response {
        let primary = matches!(key, Some(Button::Confirm(_) | Button::Prepare(_)));
        let stop = matches!(key, Some(Button::Cancel(_)));
        let mut text = RichText::new(text);
        if primary || selected {
            text = text.color(theme::INK);
        } else if stop {
            text = text.color(theme::DANGER);
        }
        let width = if ui.layout().is_vertical() {
            ui.available_width()
        } else {
            0.
        };
        let mut button = egui::Button::new(text).wrap().min_size(vec2(width, 36.));
        if selected || primary {
            button = button.fill(theme::ACCENT);
        }
        let focused = key.is_some() && key == self.focus;
        if focused {
            button = button.stroke(Stroke::new(2., theme::PAPER));
        }
        let response = ui.add_enabled(key.is_some(), button);
        if let Some(key) = key {
            let rect = response.rect.intersect(ui.clip_rect());
            self.hits.push((key, rect));
            if focused && self.reveal {
                response.scroll_to_me(None);
            }
            if response.clicked_by(PointerButton::Primary)
                && response
                    .interact_pointer_pos()
                    .is_some_and(|pos| rect.contains(pos))
            {
                self.click = Some(key);
            }
        }
        response
    }

    fn header(&mut self, ui: &mut Ui, page: &Crafting, book: &Book<'_>) {
        ui.horizontal_wrapped(|ui| {
            ui.heading("随身制作");
            self.button(ui, "返回背包", Some(Button::Leave(Panel::Inventory)), false);
            self.button(ui, "收起", Some(Button::Leave(Panel::None)), false);
            if !self.narrow {
                ui.colored_label(theme::MUTED, "F6 切换焦点　PgUp / PgDn 翻页");
            }
        });
        ui.horizontal_wrapped(|ui| {
            for tab in [Tab::Make, Tab::Dismantle, Tab::Repair, Tab::Skills] {
                let count = book.rows.iter().filter(|r| Tab::of(r) == tab).count();
                let label = if tab == Tab::Skills {
                    tab.name().to_owned()
                } else {
                    format!("{}  {count}", tab.name())
                };
                self.button(ui, &label, Some(Button::Tab(tab)), page.tab == tab);
            }
        });
        ui.separator();
    }

    fn rows(&mut self, ui: &mut Ui, page: &Crafting, book: &Book<'_>) {
        if self.narrow {
            self.status(ui, page, book);
        }
        for (i, row) in book.rows.iter().enumerate() {
            if Tab::of(row) != page.tab {
                continue;
            }
            let mut name = title(&book.frame, row);
            if row.reason.is_none() {
                name.push_str("  ·  可准备");
            }
            self.button(ui, &name, Some(Button::Row(i)), page.row == Some(i));
        }
    }

    pub fn layout(&mut self, parent: &mut Ui, rect: Rect, page: &Crafting, book: &Book<'_>) {
        self.released = parent.input(|i| i.pointer.primary_released());
        let rect = Rect::from_center_size(rect.center(), rect.size().min(vec2(1056., 760.)));
        let mut ui = parent.new_child(
            UiBuilder::new()
                .max_rect(rect)
                .id_salt(("exa-crafting", page.epoch)),
        );
        ui.set_clip_rect(rect);
        ui.painter().rect_filled(rect, 8, theme::INK);
        let body = rect.shrink(12.);
        if body.width() <= 16. || body.height() <= 16. {
            return;
        }
        let mut ui = ui.new_child(UiBuilder::new().max_rect(body));
        self.narrow = body.width() < 560. || body.height() < 280.;
        if !self.narrow {
            self.header(&mut ui, page, book);
        }
        let area = ui.available_rect_before_wrap();
        self.height = area.height();
        let split = !self.narrow && page.tab != Tab::Skills;
        let mut detail = area;
        if split {
            let mut list = area;
            list.max.x = list.left() + area.width() * 0.35;
            self.pane(&mut ui, list, page, book, true);
            detail.min.x = list.right() + 10.;
        }
        let show_list = self.narrow && page.controls.list && page.tab != Tab::Skills;
        self.pane(&mut ui, detail, page, book, show_list);
    }

    fn pane(&mut self, parent: &mut Ui, rect: Rect, page: &Crafting, book: &Book<'_>, list: bool) {
        let i = usize::from(list);
        parent.painter().rect_filled(rect, 5, theme::SURFACE);
        let mut ui = parent.new_child(UiBuilder::new().max_rect(rect.shrink(8.)).id_salt(i));
        ui.set_clip_rect(rect);
        let mut scroll = ScrollArea::vertical()
            .auto_shrink(false)
            .min_scrolled_height(0.)
            .animated(false);
        if let Some(y) = page.controls.change[i] {
            scroll = scroll.vertical_scroll_offset(y);
        }
        let output = scroll.show(&mut ui, |ui| {
            ui.set_max_width((ui.available_width() - 14.).max(1.));
            if self.narrow {
                self.header(ui, page, book);
                if !list && page.tab != Tab::Skills {
                    self.button(ui, "返回配方列表", Some(Button::List), false);
                }
            }
            if list {
                self.rows(ui, page, book);
            } else {
                self.details(ui, page, book);
            }
        });
        self.offsets[i] = output.state.clamped_offset().y;
    }
}
