use super::{Click, Notice, Pass};
use crate::theme::{self, ACCENT, DANGER, INK, MUTED, PAPER, SURFACE};
use egui::{
    pos2, vec2, Button, Color32, Event, ImeEvent, Key, RawInput, Rect, RichText, ScrollArea,
    TextEdit, Ui, UiBuilder,
};
use exa_protocol::DeathCause;

#[derive(Default, PartialEq, Eq)]
enum JournalMode {
    #[default]
    Closed,
    Open,
    Composing,
}

#[derive(Default)]
pub(super) struct Journal {
    mode: JournalMode,
    pub draft: String,
    // Text arriving after Enter belongs to the next message even within this frame.
    next_text: Vec<Event>,
    pub offset: f32,
    limit: f32,
    page: f32,
    jump: Option<f32>,
    #[cfg(test)]
    pub buttons: Vec<Rect>,
}

// Match the server World::chat byte limit. Preserve excessive input for correction.
const MAX_BYTES: usize = 512;

fn inserts_text(event: &Event) -> bool {
    match event {
        Event::Text(text)
        | Event::Paste(text)
        | Event::Ime(ImeEvent::Preedit { text, .. } | ImeEvent::Commit(text)) => !text.is_empty(),
        _ => false,
    }
}

impl Journal {
    pub fn start(&mut self) {
        self.mode = JournalMode::Open;
    }

    pub fn close(&mut self) {
        self.mode = JournalMode::Closed;
    }

    pub fn is_open(&self) -> bool {
        self.mode != JournalMode::Closed
    }

    pub fn valid(&self) -> bool {
        self.mode == JournalMode::Open
            && !self.draft.trim().is_empty()
            && self.draft.len() <= MAX_BYTES
    }

    pub fn keys(&mut self, raw: &mut RawInput, editable: bool) -> Option<Click> {
        if !self.is_open() {
            return None;
        }
        if !self.next_text.is_empty() {
            raw.events.splice(0..0, self.next_text.drain(..));
        }
        let mut click = None;
        // Enter in this batch may confirm a candidate. Never send even if Commit arrives first.
        let ime = self.mode == JournalMode::Composing
            || raw.events.iter().any(|e| matches!(e, Event::Ime(_)));
        raw.events.retain(|event| {
            if matches!(click, Some(Click::Send)) {
                match event {
                    Event::Text(_) | Event::Paste(_) => {
                        self.next_text.push(event.clone());
                        return false;
                    }
                    Event::Cut | Event::Key { pressed: true, .. } => return false,
                    _ => {}
                }
            }
            match event {
                Event::Ime(ImeEvent::Preedit { text, .. }) if !text.is_empty() => {
                    self.mode = JournalMode::Composing;
                }
                Event::Ime(ImeEvent::Preedit { .. } | ImeEvent::Commit(_)) => {
                    self.mode = JournalMode::Open;
                }
                Event::Key {
                    key,
                    pressed: true,
                    repeat,
                    ..
                } => match key {
                    Key::Escape | Key::Tab => {
                        if !ime && !repeat {
                            click = Some(Click::Close);
                        }
                        return false;
                    }
                    Key::Enter => {
                        if editable && !ime && !repeat && click.is_none() {
                            click = Some(Click::Send);
                        }
                        return false;
                    }
                    Key::PageUp | Key::PageDown if !ime => {
                        let delta = if *key == Key::PageUp {
                            -self.page
                        } else {
                            self.page
                        };
                        self.jump =
                            Some((self.jump.unwrap_or(self.offset) + delta).clamp(0., self.limit));
                        return false;
                    }
                    _ => {}
                },
                _ => {}
            }
            true
        });
        click
    }
}

fn card(ui: &mut Ui, area: Rect, width: f32, height: f32) -> Ui {
    let size = vec2(width, height).min((area.size() - vec2(16., 16.)).max(vec2(1., 1.)));
    let rect = Rect::from_center_size(area.center(), size);
    ui.painter().rect_filled(area, 0, INK.gamma_multiply(0.72));
    ui.painter().rect_filled(rect, 8, SURFACE);
    let inner = rect.shrink(12.);
    let mut child = ui.new_child(UiBuilder::new().max_rect(inner));
    child.set_clip_rect(inner);
    child
}

fn button(ui: &mut Ui, rect: Rect, text: &str, primary: bool, enabled: bool) -> bool {
    let mut child = ui.new_child(UiBuilder::new().max_rect(rect));
    child.set_clip_rect(rect);
    if !enabled {
        child.disable();
    }
    let label = RichText::new(text).color(if primary { INK } else { PAPER });
    child
        .place(
            rect,
            Button::new(label).fill(if primary { ACCENT } else { INK }),
        )
        .clicked()
}

fn scroller(ui: &mut Ui, area: Rect) -> Ui {
    let mut child = ui.new_child(UiBuilder::new().max_rect(area));
    child.set_clip_rect(area);
    child
}

impl Pass<'_, '_> {
    pub(super) fn journal(&mut self, root: &mut Ui, body: Rect) -> Option<Click> {
        let ui = &mut card(root, body, 738., 564.);
        let bounds = ui.max_rect();
        let edit_id = self.hud.edit_id();
        let journal = &mut self.hud.journal;
        let editable = !self.frame.demo && self.frame.connected;
        let mut click = None;
        let close = Rect::from_min_size(bounds.right_top() - vec2(84., 0.), vec2(84., 32.));
        let back = close.translate(vec2(-90., 0.));
        let title = Rect::from_min_max(bounds.min, pos2(back.left() - 4., back.bottom()));
        super::display::line(ui, title, "行动记录", PAPER, 18.);
        if button(ui, back, "返回背包", false, true) {
            click = Some(Click::Back);
        }
        if button(ui, close, "关闭 Esc", false, true) {
            click = Some(Click::Close);
        }

        let footer = Rect::from_min_max(bounds.left_bottom() - vec2(0., 36.), bounds.max);
        let send = Rect::from_min_max(footer.right_top() - vec2(68., 0.), footer.max);
        let edit = Rect::from_min_max(footer.min, pos2(send.left() - 8., footer.bottom()));
        if editable {
            ui.ctx().memory_mut(|m| m.request_focus(edit_id));
            let mut field = scroller(ui, edit);
            // An empty hint in egui 0.37 can delay the first character by a frame. Switch directly
            // to body layout for incoming text so brief preedit appears before commit. Keep TextEdit for input.
            let show_hint =
                journal.draft.is_empty() && !ui.input(|i| i.events.iter().any(inserts_text));
            let mut editor = TextEdit::singleline(&mut journal.draft)
                .id(edit_id)
                .desired_width(edit.width());
            if show_hint {
                editor = editor.hint_text("输入消息或 /help");
            }
            let response = field.place(edit, editor);
            if response.changed() {
                self.hud.notice = Notice::None;
            }
            if button(ui, send, "发送", true, journal.valid()) {
                click = Some(Click::Send);
            }
        } else {
            super::display::line(ui, footer, "离线漫游不可发送消息", MUTED, 16.);
        }
        let note = Rect::from_min_max(footer.min - vec2(0., 30.), footer.right_top());
        let (message, color) = if journal.draft.len() > MAX_BYTES {
            ("消息超过 512 字节，请缩短后发送", DANGER)
        } else if let Some(text) = self.hud.notice.text(self.now) {
            (text, ACCENT)
        } else {
            ("PgUp / PgDn 翻页", MUTED)
        };
        super::display::line(ui, note, message, color, 14.);
        let log = Rect::from_min_max(
            pos2(bounds.left(), close.bottom() + 8.),
            pos2(bounds.right(), note.top() - 4.),
        );
        let mut scroll = ScrollArea::vertical()
            .id_salt("记录")
            .auto_shrink([false, false])
            // Leave the bottom on page turn to prevent egui from overriding manual offset after layout.
            .stick_to_bottom(journal.jump.is_none())
            .animated(false)
            .min_scrolled_height(1.);
        if let Some(y) = journal.jump.take() {
            scroll = scroll.vertical_scroll_offset(y);
        }
        let result = scroll.show(&mut scroller(ui, log), |ui| {
            ui.set_width((ui.available_width() - 12.).max(1.));
            let world = self.frame.world;
            if !self.frame.demo {
                let kind = if self.frame.local_running {
                    "单人"
                } else {
                    "联机"
                };
                let mut identity = format!("{kind} · 玩家 {}", world.player_id);
                if matches!(world.calendar, Some((exa_protocol::GameMode::Survival, _))) {
                    if let Some(s) = &world.survival {
                        identity.push_str(&format!(" · 生存 第 {} 代", s.life.generation));
                    }
                }
                ui.colored_label(MUTED, identity);
            }
            let [x, y, z] = world.body.position;
            ui.colored_label(MUTED, format!("X {x:.1}   Y {y:.1}   Z {z:.1}"));
            for entry in &self.frame.world.log {
                let [_, r, g, b] = entry.color.to_be_bytes();
                let mut color = Color32::from_rgb(r, g, b);
                if u16::from(r) * 3 + u16::from(g) * 6 + u16::from(b) < 1350 {
                    color = PAPER;
                }
                ui.colored_label(color, &entry.text);
            }
            if !self.frame.demo && !self.frame.status.is_empty() {
                ui.colored_label(MUTED, self.frame.status);
            }
        });
        journal.offset = result.state.clamped_offset().y;
        journal.limit = (result.content_size.y - result.inner_rect.height()).max(0.);
        journal.page = (result.inner_rect.height() - 26.).max(24.);
        #[cfg(test)]
        {
            journal.buttons = vec![back, close, edit, send, log, note];
        }
        click
    }

    pub(super) fn death(&mut self, root: &mut Ui) -> Option<Click> {
        let m = self.frame.world;
        let s = m.survival.as_ref()?;
        let (day, hour, minute) = s.life.died_at?.calendar();
        let cause = match s.death_cause.unwrap_or(DeathCause::Unknown) {
            DeathCause::Unknown => "死因未知",
            DeathCause::Combat => "战斗",
            DeathCause::BloodLoss => "失血",
            DeathCause::Dehydration => "脱水",
            DeathCause::Starvation => "饥饿",
            DeathCause::Hypothermia => "失温",
            DeathCause::OutOfWorld => "坠出世界",
        };
        let area = root.max_rect();
        let ui = &mut card(root, area, 536., 336.);
        let bounds = ui.max_rect();
        let left = Rect::from_min_size(
            bounds.left_bottom() - vec2(0., 40.),
            vec2((bounds.width() - 8.) * 0.55, 40.),
        );
        let right = Rect::from_min_max(left.right_top() + vec2(8., 0.), bounds.max);
        let detail = Rect::from_min_max(bounds.min, right.right_top() - vec2(0., 8.));
        ScrollArea::vertical()
            .id_salt("死亡")
            .min_scrolled_height(1.)
            .show(&mut scroller(ui, detail), |ui| {
                ui.set_width((ui.available_width() - 12.).max(1.));
                ui.label(
                    RichText::new(format!("第 {} 代结束 · {cause}", s.life.generation))
                        .font(theme::display(24.)),
                );
                let [x, y, z] = m.body.position;
                ui.colored_label(
                    DANGER,
                    format!("第 {day} 天 {hour:02}:{minute:02}    X {x:.1}   Y {y:.1}   Z {z:.1}"),
                );
                let n = &s.needs;
                let cuts = n.wounds.iter().filter(|w| w.bleeding > 0).count();
                ui.label(format!(
                    "饱食 {:.1}%    水分 {:.1}%    疲劳 {:.1}%\n体温 {:.2}°C    流血 {cuts} 处",
                    n.food as f32 / 100.,
                    n.water as f32 / 100.,
                    n.fatigue as f32 / 100.,
                    n.thermal.temperature as f32 / 100.
                ));
                ui.colored_label(
                    MUTED,
                    self.view.settings.bindings.hint("遗物包对所有人开放，靠近后按 G 拾取。\n下一代从出生区重新出发，世界进度保留。"),
                );
                if !m.container_error.is_empty() {
                    ui.colored_label(DANGER, &m.container_error);
                } else if let Some(text) = self.hud.notice.text(self.now) {
                    ui.colored_label(ACCENT, text);
                }
            });
        #[cfg(test)]
        {
            self.hud.journal.buttons = vec![left, right, detail];
        }
        let ready =
            self.frame.connected && !self.frame.seat_pending && !self.hud.notice.awaiting(self.now);
        let create = button(ui, left, "创建下一代角色", true, ready);
        let home = button(ui, right, "返回主菜单", false, true);
        if home {
            Some(Click::Home)
        } else if create && ready {
            Some(Click::Successor)
        } else {
            None
        }
    }
}
