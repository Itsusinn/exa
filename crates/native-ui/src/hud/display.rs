use super::{readings, Capture, Pass};
use crate::icons;
use crate::theme::{ACCENT, BORDER, DANGER, GOOD, INK, MUTED, PAPER, SURFACE};
use egui::{pos2, vec2, Color32, Rect, Stroke, StrokeKind, Ui};
use exa_protocol::HOTBAR_SLOTS;

/// Bound each reading separately. Long names, commands and high-DPI fallback glyphs cannot invade the next cell.
pub(super) fn line(ui: &Ui, rect: Rect, text: &str, tint: Color32, size: f32) {
    if text.is_empty() || !rect.is_positive() {
        return;
    }
    crate::theme::fitted_line(
        ui.painter(),
        rect,
        text,
        tint,
        size.min(rect.height() * 0.75),
        (rect.width() - 4.).max(1.),
    );
}

fn row(rect: Rect, index: usize, count: usize) -> Rect {
    let h = rect.height() / count as f32;
    Rect::from_min_size(rect.min + vec2(0., h * index as f32), vec2(rect.width(), h))
}

fn centered(rect: Rect, top: f32, width: f32, height: f32) -> Rect {
    let size = vec2(width.min(rect.width()), height);
    Rect::from_center_size(pos2(rect.center().x, top + height * 0.5), size)
}

// Keep complete shortcuts on one line. Drop trailing suggestions before shrinking the main action.
fn shortcut_line(ui: &Ui, rect: Rect, mut text: &str, color: Color32, ordinary: bool) {
    let width = rect.width() - 6.;
    loop {
        let galley =
            ui.painter()
                .layout_no_wrap(text.into(), egui::FontId::proportional(16.), color);
        let size = (16. * width / galley.size().x).min(16.);
        if ordinary && size < 13. {
            if let Some((shorter, _)) = text.rsplit_once("    ") {
                text = shorter;
                continue;
            }
        }
        line(ui, rect, text, color, size.max(11.));
        break;
    }
}

fn sight(ui: &Ui, expanded: bool, invalid: bool) {
    let c = ui.max_rect().center();
    let painter = ui.painter();
    let color = if invalid {
        DANGER
    } else if expanded {
        ACCENT
    } else {
        PAPER
    };
    if !invalid {
        painter.circle_filled(c, 3., INK);
        painter.circle_filled(c, 1.6, color);
    }
    if expanded || invalid {
        for (x, y) in [(1., 0.), (-1., 0.), (0., 1.), (0., -1.)] {
            let dir = if invalid {
                vec2(x - y, x + y).normalized()
            } else {
                vec2(x, y)
            };
            let from = if invalid { c } else { c + dir * 5. };
            painter.line_segment([from - dir, c + dir * 11.], Stroke::new(4., INK));
            painter.line_segment([from, c + dir * 10.], Stroke::new(2., color));
        }
    }
}

impl Pass<'_, '_> {
    fn plate(&mut self, ui: &Ui, rect: Rect) {
        self.hud.regions.push(rect);
        ui.painter().rect_filled(rect, 5, INK.gamma_multiply(0.94));
    }

    fn hp(&self) -> (String, Vec<String>) {
        let m = self.frame.world;
        let flight = if m.flying { "  飞行" } else { "" };
        let warnings = readings::alerts(
            m.hp,
            m.survival.as_ref().map(|s| &s.needs),
            self.now < self.hud.feedback.hurt_until,
        );
        (format!("HP {}/100{flight}", m.hp), warnings)
    }

    pub(super) fn banner(&mut self, ui: &Ui) -> Rect {
        let mut area = ui.max_rect();
        let (mut hp, alerts) = self.hp();
        if let Some(r) = self
            .frame
            .world
            .survival
            .as_ref()
            .and_then(|s| s.needs.rest)
        {
            hp.push_str(&format!("    短休 {} 秒", r.remaining_seconds));
        }
        let split = area.width() < 560. && !alerts.is_empty();
        let rect = centered(area, area.top() + 4., 760., if split { 48. } else { 30. });
        self.plate(ui, rect);
        let color = if alerts.is_empty() { PAPER } else { DANGER };
        let warnings = alerts.join("    ");
        let tip = self.goal_tip().filter(|_| {
            alerts.is_empty()
                && rect.width() >= 340.
                && self
                    .frame
                    .world
                    .survival
                    .as_ref()
                    .is_some_and(|s| s.needs.rest.is_none())
        });
        if split {
            line(ui, row(rect, 0, 2), &hp, color, 16.);
            line(ui, row(rect, 1, 2), &warnings, color, 15.);
        } else if let Some(tip) = tip {
            let size = (rect.width() / 34.).min(15.);
            line(ui, rect, &format!("{hp}    开局 · {tip}"), PAPER, size);
        } else {
            line(ui, rect, &format!("{hp}    {warnings}"), color, 16.);
        }
        area.min.y = rect.bottom() + 4.;
        area
    }

    pub(super) fn play(&mut self, ui: &Ui) {
        let screen = ui.max_rect();
        let area = screen.shrink(8.);
        let mut unit = (area.height() / 312.).clamp(0.1, 1.);
        // Reserve space for two readings and the held name in short windows. Preserve normal HUD proportions.
        if self.view.utility.is_some() {
            // Allow 44 units for hints, 62 for the hotbar and 62 times 0.46 for names, plus gaps and three lines.
            unit = unit.min(((area.height() * 0.5 - 57.) / 135.).max(0.1));
        }
        let m = self.frame.world;
        let hurt = (self.hud.feedback.hurt_until - self.now).max(0.) as f32;
        if self.view.settings.motion && (hurt > 0. || m.hp <= 30) {
            let red = Color32::from_rgba_unmultiplied(186, 32, 24, 48 + (hurt * 64.) as u8);
            for x in [screen.left(), screen.right() - 6.] {
                ui.painter().rect_filled(
                    Rect::from_min_size(pos2(x, screen.top()), vec2(6., screen.height())),
                    0,
                    red,
                );
            }
        }

        let bar = centered(area, area.bottom() - 62. * unit, 610., 62. * unit);
        let wide = bar.left() - area.left() >= 270. && area.height() >= 480.;
        let heading = Rect::from_min_size(
            pos2((area.right() - 448.).max(area.left()), area.top()),
            vec2(area.width().min(448.), 28. * unit),
        );
        self.plate(ui, heading);
        line(ui, heading, &readings::heading(self.frame), PAPER, 16.);
        let vitals = if wide {
            let h = if m.survival.is_some() { 158. } else { 76. };
            Rect::from_min_size(area.left_bottom() - vec2(0., h), vec2(260., h))
        } else {
            centered(area, heading.bottom() + 4., 560., 78. * unit)
        };
        self.vitals(ui, vitals, wide);
        let captured = self.view.capture == Capture::Captured;
        // Reserve both a persistent tool warning and hover text even before the pointer moves.
        let mut pitch = bar.height() * 0.46 + 4.;
        if !captured {
            pitch = pitch.min((bar.top() - screen.center().y - 48. * unit) * 0.5);
        }
        self.hotbar(ui, bar, pitch);
        let invalid = captured && self.view.hint.as_ref().is_some_and(|h| h.invalid);
        let hint = if self.frame.seat_pending {
            "等待服务器确认座位…".into()
        } else if captured {
            readings::interaction(self.frame, &self.view)
        } else if self.view.capture != Capture::Free {
            String::new()
        } else if self.frame.demo {
            "左键开始控制视角    Esc 释放鼠标".into()
        } else {
            "左键开始控制视角（首击不采集）    Esc 释放鼠标".into()
        };
        if captured {
            sight(ui, !hint.is_empty(), invalid);
        }
        if !hint.is_empty() {
            let rect = if captured {
                centered(area, screen.center().y + 18. * unit, 548., 26. * unit)
            } else {
                // Keep the aim point and nearby gauges clear when the pointer is free.
                centered(area, bar.top() - 2. * pitch - 30. * unit, 390., 26. * unit)
            };
            self.plate(ui, rect);
            shortcut_line(
                ui,
                rect,
                &hint,
                if invalid { DANGER } else { ACCENT },
                captured && self.view.hint.is_none(),
            );
            if captured && !invalid && !self.frame.seat_pending {
                if let Some(utility) = &self.view.utility {
                    let mut space = if wide { bar } else { area };
                    space.min.y = rect.bottom() + 3.;
                    space.max.y = bar.top() - bar.height() * 0.46 - 6.;
                    utility.paint(ui, space);
                }
            }
        }
        let mut bottom = screen.center().y - 16.;
        if let Some((text, color)) = self.hud.feedback.message(self.frame, self.now) {
            let rect = centered(area, screen.center().y - 44. * unit, 484., 26. * unit);
            self.plate(ui, rect);
            line(ui, rect, &text, color, 16.);
            bottom = rect.top() - 2.;
        }
        if let Some(tip) = self.goal_tip() {
            let mut space = area;
            space.max.y = bottom;
            if wide {
                space.max.x = heading.left() - 4.;
            } else {
                space.min.y = vitals.bottom() + 2.;
            }
            self.goals(ui, space, &tip, wide);
        }
    }

    fn goals(&mut self, ui: &Ui, space: Rect, tip: &str, wide: bool) {
        let folded = self.hud.goals.folded;
        let steps = self.hud.goals.steps();
        let count = steps.iter().filter(|&&done| done).count();
        let compact = space.height() < 50. || space.width() < 450.;
        let (width, height) = if folded {
            (130., 26.)
        } else if compact {
            (500., 26.)
        } else {
            (460., 50.)
        };
        if space.height() < 18. || space.width() < 260. {
            return;
        }
        let mut rect = centered(space, space.top(), width, space.height().min(height));
        if wide {
            rect.set_left(space.left());
            rect.set_right(space.left() + width);
        }
        self.plate(ui, rect);
        if folded {
            line(ui, rect, tip, MUTED, 15.);
        } else if compact {
            let size = (rect.width() / 30.).min(14.);
            line(
                ui,
                rect,
                &format!("F1  开局 {count}/4    {tip}"),
                PAPER,
                size,
            );
        } else {
            let head = row(rect, 0, 2);
            let mut title = head;
            title.max.x = title.left() + 104.;
            line(ui, title, &format!("开局目标 {count}/4"), ACCENT, 15.);
            let mut toggle = head;
            toggle.min.x = toggle.right() - 70.;
            line(ui, toggle, "F1 收起", MUTED, 14.);
            let width = (toggle.left() - title.right()) / 4.;
            for (i, label) in ["WASD 移动", "左键采木", "Tab 背包", "C 制板"]
                .iter()
                .enumerate()
            {
                let min = pos2(title.right() + i as f32 * width, head.top());
                let cell = Rect::from_min_size(min, vec2(width, head.height()));
                line(ui, cell, label, if steps[i] { GOOD } else { MUTED }, 13.);
                if steps[i] {
                    ui.painter().hline(
                        cell.shrink(6.).x_range(),
                        cell.bottom(),
                        Stroke::new(2., GOOD),
                    );
                }
            }
            line(ui, row(rect, 1, 2), tip, PAPER, 16.);
        }
    }

    fn vitals(&mut self, ui: &Ui, rect: Rect, wide: bool) {
        self.plate(ui, rect);
        let (hp, alerts) = self.hp();
        let m = self.frame.world;
        let critical = m.hp <= 30;
        let color = if alerts.is_empty() { PAPER } else { DANGER };
        let mut left = rect.shrink(4.);
        let mut right = left;
        if let Some(s) = &m.survival {
            let n = &s.needs;
            if wide {
                left.max.y = rect.center().y;
                right.min.y = left.bottom();
            } else {
                left.max.x = rect.center().x - 6.;
                right.min.x = rect.center().x;
            }
            let food = format!(
                "饱食 {:.1}%    水分 {:.1}%",
                n.food as f32 / 100.,
                n.water as f32 / 100.
            );
            line(ui, row(right, 0, 3), &food, PAPER, 15.);
            line(ui, row(right, 1, 3), &readings::rest(m.hp, n), PAPER, 14.);
            line(ui, row(right, 2, 3), &readings::thermal(n), PAPER, 15.);
        }
        let mut bar = row(left, 0, 3);
        bar.min.y = bar.max.y - 3.;
        ui.painter().rect_filled(bar, 1, BORDER);
        bar.max.x = bar.left() + bar.width() * m.hp.clamp(0, 100) as f32 / 100.;
        ui.painter()
            .rect_filled(bar, 1, if critical { DANGER } else { GOOD });
        let mut number = row(left, 0, 3);
        number.max.y -= 3.;
        line(ui, number, &hp, color, 16.);
        for (i, text) in alerts.iter().enumerate() {
            line(ui, row(left, i + 1, 3), text, DANGER, 15.);
        }
    }

    fn hotbar(&mut self, ui: &Ui, bar: Rect, pitch: f32) {
        self.hud.regions.push(bar);
        let width = bar.width() / HOTBAR_SLOTS as f32;
        let selected = self.frame.world.inventory.selected;
        let mut hovered = None;
        let mut caption = false;
        for i in 0..HOTBAR_SLOTS {
            let rect = Rect::from_min_size(
                bar.min + vec2(width * i as f32, 0.),
                vec2(width, bar.height()),
            )
            .shrink(1.);
            let chosen = i == usize::from(selected);
            let edge = if chosen { ACCENT } else { BORDER };
            ui.painter().rect(
                rect,
                5,
                if chosen { SURFACE } else { INK },
                Stroke::new(if chosen { 2. } else { 1. }, edge),
                StrokeKind::Inside,
            );
            let stack = readings::stack(self.frame, i as u8);
            icons::Cell {
                key: &(i + 1).to_string(),
                selected: chosen,
                dim: false,
                held: None,
            }
            .paint(ui.painter(), rect, stack.as_ref());
            let worn = stack.as_ref().is_some_and(|s| s.worn());
            let showing = chosen && (worn || self.now < self.hud.feedback.held_until);
            let hover = self.view.capture == Capture::Free && ui.rect_contains_pointer(rect);
            if showing || hover {
                let text = stack.map_or_else(
                    || "空手".into(),
                    |s| format!("{}  ·  {}", s.name, icons::detail(&s)),
                );
                if showing {
                    caption = true;
                    self.caption(ui, bar, pitch, &text, worn);
                } else {
                    hovered = Some((text, worn));
                }
            }
        }
        // Tooltips are paint-only. Preserve HUD hit areas and low-durability warnings.
        if let Some((text, worn)) = hovered {
            let above = if caption { 2. } else { 1. };
            let r = centered(bar, bar.top() - pitch * above, 460., pitch - 4.);
            ui.painter().rect_filled(r, 5, INK);
            line(ui, r, &text, if worn { DANGER } else { PAPER }, 16.);
        }
    }

    fn caption(&mut self, ui: &Ui, bar: Rect, pitch: f32, text: &str, worn: bool) {
        let rect = centered(bar, bar.top() - pitch, 460., pitch - 4.);
        self.plate(ui, rect);
        let mut color = if worn { DANGER } else { PAPER };
        if !worn && self.view.settings.motion {
            color = color.gamma_multiply(
                ((self.hud.feedback.held_until - self.now) / 0.3).clamp(0., 1.) as f32,
            );
        }
        line(ui, rect, text, color, 16.);
    }
}
