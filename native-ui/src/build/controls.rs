use super::{industry, theme, Kind, Panel, Specs};
use egui::{
    vec2, Event, Key, PointerButton, RawInput, Rect, Response, RichText, ScrollArea, Stroke,
    TextEdit, Ui, UiBuilder,
};
use exa_protocol::{ColumnDesign, TankSize};

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(super) enum Button {
    Edit(usize),
    Step(usize, u8),
    Import,
    Apply(Option<TankSize>),
    Leave(Panel),
}

#[derive(Default)]
pub(super) struct Controls {
    pub(super) hits: Vec<(Button, Rect)>,
    pub(super) focus: Option<Button>,
    pub(super) leave: Option<Panel>,
    shown_hits: Vec<(Button, Rect)>,
    shown_focus: Option<Button>,
    reveal: bool,
    pressed: Option<Button>,
    queued: Option<Button>,
}

impl Controls {
    pub(super) fn presented(&mut self) {
        self.shown_hits.clone_from(&self.hits);
        self.shown_focus = self.focus;
    }

    pub(super) fn discard_unpresented(&mut self) {
        self.hits.clone_from(&self.shown_hits);
        self.focus = self.shown_focus;
        self.leave = None;
        self.clear_edges();
    }

    fn clear_edges(&mut self) {
        self.pressed = None;
        self.queued = None;
        self.reveal = false;
    }

    pub(super) fn cycle(&mut self, backwards: bool) {
        // Plus and minus assist mouse editing. F6 goes straight from diameter to height.
        let stops: Vec<_> = self
            .hits
            .iter()
            .map(|h| h.0)
            .filter(|b| !matches!(b, Button::Step(..)))
            .collect();
        let n = stops.len();
        if n == 0 {
            return;
        }
        let current = stops.iter().position(|&b| Some(b) == self.focus);
        self.focus = Some(
            stops[if backwards {
                (current.unwrap_or(0) + n - 1) % n
            } else {
                current.map_or(0, |i| (i + 1) % n)
            }],
        );
        self.reveal = true;
    }

    pub(super) fn activate(&mut self) {
        if matches!(self.focus, Some(Button::Edit(_))) {
            self.cycle(false);
        } else if self
            .hits
            .iter()
            .any(|(b, r)| Some(*b) == self.focus && r.is_positive())
        {
            self.queued = self.focus;
        } else {
            self.reveal = true;
        }
    }

    pub(super) fn input(&mut self, raw: &mut RawInput) {
        raw.events.retain_mut(|event| match event {
            Event::Key {
                key: Key::F6 | Key::Tab | Key::Escape | Key::Enter | Key::Space,
                ..
            } => false,
            Event::Text(text) | Event::Paste(text) => {
                !text.is_empty() && text.bytes().all(|b| b.is_ascii_digit())
            }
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

    pub(super) fn finish(&mut self, draw: Option<Drawing>) -> Option<Button> {
        if let Some(panel) = self.leave.take() {
            self.clear_edges();
            return Some(Button::Leave(panel));
        }
        let Some(draw) = draw else {
            self.hits.clear();
            self.focus = None;
            self.clear_edges();
            return None;
        };
        self.hits = draw.hits;
        let focus = if self.reveal {
            self.focus
        } else {
            draw.edit.or(self.focus)
        };
        self.reveal = false;
        let mouse = draw.click.filter(|&b| self.pressed == Some(b));
        if draw.released || self.queued.is_some() {
            self.pressed = None;
        }
        let enabled = |b: &Button| self.hits.iter().any(|h| h.0 == *b);
        let next = self.queued.take().or(mouse).filter(enabled);
        self.focus = next
            .map(|b| match b {
                Button::Step(i, _) => Button::Edit(i),
                _ => b,
            })
            .or(focus)
            .filter(enabled);
        next
    }
}

#[derive(Default)]
pub(super) struct Drawing {
    pub(super) click: Option<Button>,
    hits: Vec<(Button, Rect)>,
    edit: Option<Button>,
    released: bool,
    focus: Option<Button>,
    reveal: bool,
}

impl Drawing {
    fn record(&mut self, ui: &Ui, b: Button, response: Response) {
        let rect = response.rect.intersect(ui.clip_rect());
        self.hits.push((b, rect));
        if self.focus == Some(b) && self.reveal {
            response.request_focus();
            response.scroll_to_me(None);
        }
        if matches!(b, Button::Edit(_)) && response.has_focus() {
            self.edit = Some(b);
        }
        if response.clicked_by(PointerButton::Primary)
            && response
                .interact_pointer_pos()
                .is_some_and(|p| rect.contains(p))
        {
            self.click = Some(b);
        }
    }

    fn button(&mut self, ui: &mut Ui, label: &str, key: Option<Button>) {
        let width = if ui.layout().is_vertical() {
            ui.available_width()
        } else {
            36.
        };
        let primary = matches!(key, Some(Button::Apply(_)));
        let mut text = RichText::new(label);
        if primary {
            text = text.color(theme::INK);
        }
        let mut button = egui::Button::new(text).wrap().min_size(vec2(width, 36.));
        if primary {
            button = button.fill(theme::ACCENT);
        }
        if key.is_some() && self.focus == key {
            button = button.stroke(Stroke::new(2., theme::PAPER));
        }
        let response = ui.add_enabled(key.is_some(), button);
        if let Some(key) = key {
            self.record(ui, key, response);
        }
    }

    fn number(&mut self, ui: &mut Ui, i: usize, text: &mut String) {
        let (label, range) = if i == 0 {
            ("直径", 2..=6)
        } else {
            ("高度", 3..=12)
        };
        ui.label(format!("{label}   {}–{} m", range.start(), range.end()));
        ui.horizontal_wrapped(|ui| {
            let step = |s: &str, delta: i8| {
                let value = s.parse::<u8>().ok()?.checked_add_signed(delta)?;
                range.contains(&value).then_some(Button::Step(i, value))
            };
            self.button(ui, "−", step(text, -1));
            let response = ui.add(
                TextEdit::singleline(text)
                    .desired_width(68.)
                    .char_limit(2)
                    .align(egui::Align2::CENTER_CENTER),
            );
            self.record(ui, Button::Edit(i), response);
            self.button(ui, "+", step(text, 1));
        });
    }

    fn contents(&mut self, ui: &mut Ui, page: &mut Specs, title: &str) {
        let Some(s) = page.selection.as_ref() else {
            return;
        };
        ui.heading(format!("{title} · 建造规格"));
        ui.separator();
        let apply = if s.kind.is_column() {
            let design = s.column.as_ref();
            ui.colored_label(theme::ACCENT, structure(design));
            ui.label(if s.kind == Kind::RefluxColumn {
                "五口 · 进料、塔顶蒸气、回流、塔底液、再沸返回。检查冷凝、回流和再沸接管。"
            } else {
                "三口 · 进料、塔顶和塔底产品。仅检查外部接管。"
            });
            ui.colored_label(
                theme::MUTED,
                "仅作结构规划，工艺未经验证。含塔管组暂停运行。",
            );
            if !page.notice.is_empty() {
                ui.colored_label(theme::DANGER, &page.notice);
            }
            let ready = page.pending.is_none();
            self.button(
                ui,
                if ready {
                    "导入塔体设计"
                } else {
                    "正在读取设计…"
                },
                ready.then_some(Button::Import),
            );
            (ready && design.is_some()).then_some(Button::Apply(None))
        } else {
            for (i, text) in page.fields.iter_mut().enumerate() {
                self.number(ui, i, text);
            }
            let size = page.tank();
            if let Some(m3) = size.and_then(industry::capacity_m3) {
                ui.colored_label(theme::ACCENT, format!("有效容量  {:.1} L", m3 * 1000.));
            } else {
                ui.colored_label(theme::DANGER, "请填写范围内的整数。");
            }
            ui.label("喷嘴位于底部两侧。");
            if !page.notice.is_empty() {
                ui.colored_label(theme::DANGER, &page.notice);
            }
            size.map(|t| Button::Apply(Some(t)))
        };
        ui.colored_label(theme::MUTED, "建造每台消耗 1 件，建成后规格固定。");
        self.button(ui, "应用并预览", apply);
        self.button(ui, "取消", Some(Button::Leave(Panel::None)));
        ui.colored_label(theme::MUTED, "F6 下一项　Shift + F6 上一项　Esc 取消");
    }

    pub(super) fn layout(&mut self, ui: &mut Ui, area: Rect, page: &mut Specs, title: &str) {
        self.focus = page.controls.focus;
        self.reveal = page.controls.reveal;
        self.released = ui.input(|i| i.pointer.primary_released());
        let rect = Rect::from_center_size(area.center(), area.size().min(vec2(460., 500.)));
        ui.painter_at(rect).rect_filled(rect, 8, theme::INK);
        let body = rect.shrink(12.);
        if !body.is_positive() {
            return;
        }
        let mut panel = ui.new_child(
            UiBuilder::new()
                .max_rect(body)
                .id_salt(("specs", page.epoch)),
        );
        panel.set_clip_rect(body);
        ScrollArea::vertical()
            .auto_shrink(false)
            .min_scrolled_height(0.)
            .animated(false)
            .show(&mut panel, |ui| self.contents(ui, page, title));
    }
}

pub(super) fn structure(design: Option<&ColumnDesign>) -> String {
    match design {
        None => "尚无建造设计。请导入文件，或返回游戏按 J 准备设计。".into(),
        Some(d) => format!(
            "直径 {} m · 塔高 {} m\n{} 块理想板 · 进料板 {}",
            d.diameter,
            d.size()[1],
            d.spec.trays,
            d.spec.feed_tray
        ),
    }
}
