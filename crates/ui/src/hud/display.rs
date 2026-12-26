use super::{readings, target::Card, Capture, Pass};
use crate::theme::{ACCENT, BORDER, DANGER, GOOD, INK, MUTED, PAPER, SURFACE};
use crate::{icons, vitals};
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

pub(super) fn reading(ui: &Ui, rect: Rect, text: &str, tint: Color32, size: f32) {
    // Font hinting rounds each glyph at the active DPI. Check the scaled line again.
    let mut size = size.min(rect.height() * 0.75);
    for _ in 0..3 {
        let width = ui
            .painter()
            .layout_no_wrap(text.into(), egui::FontId::proportional(size), tint)
            .size()
            .x;
        if width <= rect.width() - 5. || size <= 8. {
            break;
        }
        size = (size * (rect.width() - 6.) / width - 0.25).max(8.);
    }
    line(ui, rect, text, tint, size);
}

fn row(rect: Rect, index: usize, count: usize) -> Rect {
    let h = rect.height() / count as f32;
    Rect::from_min_size(rect.min + vec2(0., h * index as f32), vec2(rect.width(), h))
}

fn centered(rect: Rect, top: f32, width: f32, height: f32) -> Rect {
    let size = vec2(width.min(rect.width()), height);
    Rect::from_center_size(pos2(rect.center().x, top + height * 0.5), size)
}

fn text_width(ui: &Ui, text: &str, size: f32) -> f32 {
    ui.painter()
        .layout_no_wrap(text.into(), egui::FontId::proportional(size), PAPER)
        .size()
        .x
        + 20.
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

    fn hp(&self) -> String {
        let m = self.frame.world;
        let flight = if m.flying { "  飞行" } else { "" };
        let mut hp = format!("HP {}/100{flight}", m.hp);
        if m.hp <= 30 {
            hp.push_str("  生命垂危");
        }
        if let Some(n) = self.needs() {
            let injury = vitals::injury(n);
            if !injury.is_empty() {
                hp.push_str(&format!("    {injury}"));
            }
        }
        hp
    }

    pub(super) fn banner(&mut self, ui: &Ui) -> Rect {
        let mut area = ui.max_rect();
        if self.frame.demo {
            let rect = centered(area, area.top() + 4., 300., 30.);
            self.plate(ui, rect);
            reading(ui, rect, "离线漫游 · 只读    不联机，不存档", PAPER, 15.);
            area.min.y = rect.bottom() + 4.;
            return area;
        }
        let mut hp = self.hp();
        let alerts = self.alerts();
        if let Some(r) = self.needs().and_then(|n| n.rest) {
            hp.push_str(&format!(
                "    短休 {}",
                vitals::duration(r.remaining_seconds)
            ));
        }
        // Measure the actual font. Reserve distinct rows before laying out any panel.
        let mut lines = vec![(
            &hp,
            if self.frame.world.hp <= 30 {
                DANGER
            } else {
                PAPER
            },
        )];
        lines.extend(alerts.iter().map(|a| (&a.text, a.color)));
        let width = area.width().min(820.);
        let widths: Vec<_> = lines
            .iter()
            .map(|(text, color)| {
                ui.painter()
                    .layout_no_wrap((*text).clone(), egui::FontId::proportional(15.), *color)
                    .size()
                    .x
                    + 16.
            })
            .collect();
        let total = widths.iter().sum::<f32>();
        let split = total > width;
        let height = if split { 24. * lines.len() as f32 } else { 30. };
        let rect = centered(area, area.top() + 4., width, height);
        self.plate(ui, rect);
        if let Some(tip) = self.goal_tip().filter(|_| {
            self.frame.world.hp > 30
                && alerts.is_empty()
                && width >= 340.
                && self.needs().is_some_and(|n| n.rest.is_none())
        }) {
            let size = (width / 34.).min(15.);
            line(ui, rect, &format!("{hp}    开局 · {tip}"), PAPER, size);
        } else {
            let mut x = rect.center().x - total * 0.5;
            for (i, (text, color)) in lines.iter().enumerate() {
                let cell = if split {
                    row(rect, i, lines.len())
                } else {
                    let cell =
                        Rect::from_min_size(pos2(x, rect.top()), vec2(widths[i], rect.height()));
                    x += widths[i];
                    cell
                };
                reading(ui, cell, text, *color, 15.);
            }
        }
        area.min.y = rect.bottom() + 4.;
        area
    }

    fn roaming(&mut self, ui: &Ui, area: Rect) {
        let size = vec2(area.width().min(238.), area.height().min(30.));
        let badge = Rect::from_min_size(area.right_top() - vec2(size.x, 0.), size);
        self.plate(ui, badge);
        reading(ui, badge, "离线漫游 · 只读    Esc 菜单", PAPER, 16.);
        if self.view.capture == Capture::Captured {
            sight(ui, false, false);
        } else if self.view.capture == Capture::Free {
            // Keep the centre clear for the click that starts camera control.
            let height = (area.height() * 0.45).min(84.);
            let guide = centered(area, area.bottom() - height, 372., height);
            self.plate(ui, guide);
            for (i, (text, color)) in [
                ("左击画面控制视角    WASD / 方向键移动", ACCENT),
                ("Space 跳跃    试试贴墙走、跳上石阶", PAPER),
                ("不能采集或拾取，不联机，不存档", MUTED),
            ]
            .into_iter()
            .enumerate()
            {
                reading(
                    ui,
                    row(guide, i, 3),
                    &self.view.settings.bindings.hint(text),
                    color,
                    16.,
                );
            }
        }
    }

    pub(super) fn play(&mut self, ui: &Ui) {
        let screen = ui.max_rect();
        let area = screen.shrink(8.);
        if self.frame.demo {
            return self.roaming(ui, area);
        }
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

        let width = (area.width() * 0.8).clamp(490., 610.);
        let height = (area.height() * 0.13).clamp(48., 62.) * unit;
        let bar = centered(area, area.bottom() - height, width, height);
        let captured = self.view.capture == Capture::Captured;
        // Reserve both a persistent tool warning and hover text even before the pointer moves.
        let mut pitch = bar.height() * 0.46 + 4.;
        if !captured {
            pitch = pitch.min((bar.top() - screen.center().y - 48. * unit) * 0.5);
        }

        let invalid = captured
            && self.view.hint.as_ref().map_or_else(
                || {
                    self.view
                        .block
                        .and_then(|b| b.place)
                        .is_some_and(|p| p.blocked.is_some())
                },
                |h| h.invalid,
            );
        let hint = if self.frame.seat_pending {
            "等待服务器确认座位…".into()
        } else if captured {
            self.view
                .settings
                .bindings
                .hint(&readings::interaction(self.frame, &self.view))
        } else if self.view.capture != Capture::Free {
            String::new()
        } else {
            "左键开始控制视角（首击不采集）    Esc 释放鼠标".into()
        };
        self.corners(ui, area, hint.is_empty());
        let caption = self.hotbar(ui, bar, pitch, &hint);
        if captured {
            sight(ui, !hint.is_empty(), invalid);
        }
        if !hint.is_empty() {
            let top = if captured {
                screen.center().y + 18. * unit
            } else {
                bar.top() - (if caption { 2. } else { 1. }) * pitch - 30. * unit
            };
            let width = text_width(ui, &hint, 16.).min(620.);
            let tint = if invalid { DANGER } else { ACCENT };
            let rect = centered(area, top, width, 26. * unit);
            // Keep long pipe specifications, costs and cancellation keys readable in short windows.
            if captured
                && self.view.hint.is_some()
                && self.view.utility.is_none()
                && text_width(ui, &hint, 13.) > rect.width()
            {
                let space = bar.top() - pitch - top - 2.;
                for size in [14., 13., 12., 11.] {
                    let galley = ui.painter().layout(
                        hint.clone(),
                        egui::FontId::proportional(size),
                        tint,
                        rect.width() - 12.,
                    );
                    let height = galley.size().y + 4.;
                    if height <= space {
                        let plate = centered(area, top, width, height);
                        self.plate(ui, plate);
                        ui.painter_at(plate).galley(
                            plate.center() - galley.size() * 0.5,
                            galley,
                            tint,
                        );
                        return;
                    }
                }
            }
            self.plate(ui, rect);
            reading(ui, rect, &hint, tint, 16.);
            if captured && !invalid && !self.frame.seat_pending {
                if let Some(utility) = &self.view.utility {
                    let mut space = area;
                    space.min.y = rect.bottom() + 3.;
                    space.max.y = bar.top() - pitch - 2.;
                    utility.paint(ui, space);
                }
            }
        }
    }

    fn fade(&self, until: f64) -> f32 {
        if self.view.settings.motion {
            ((until - self.now) / 0.35).clamp(0., 1.) as f32
        } else {
            1.
        }
    }

    fn notification(&mut self, ui: &Ui, rect: Rect, text: &str, color: Color32, alpha: f32) {
        self.hud.regions.push(rect);
        ui.painter()
            .rect_filled(rect, 5, INK.gamma_multiply(0.94 * alpha));
        reading(ui, rect, text, color.gamma_multiply(alpha), 15.);
    }

    fn corners(&mut self, ui: &Ui, area: Rect, idle_aim: bool) {
        let mut hp = self.hp();
        let alerts = self.alerts();
        let mut status = Vec::new();
        let survival = self.needs();
        if let Some(n) = survival {
            if self.can_rest(n)
                && self.frame.world.hp > 30
                && n.wounds.iter().all(|w| w.damage == 0)
            {
                if idle_aim
                    && !self.view.provision_pending
                    && n.near_spawn
                    && n.claim_in == 0
                    && alerts.is_empty()
                {
                    hp.push_str(&self.view.settings.bindings.hint("    K 领食水与绷带"));
                } else if !self.hud.goals.daylight.seek_shelter(n)
                    && (self.hud.goals.folded || !self.hud.goals.complete())
                {
                    hp.push_str(&self.view.settings.bindings.hint("    Z 短休"));
                }
            }
            if let Some(rest) = self.rest(n) {
                status.push((self.view.settings.bindings.hint(&rest), PAPER));
            }
            if n.thermal.cold != exa_protocol::Cold::Normal || n.thermal.change != 0 {
                status.push((readings::thermal(n), PAPER));
            }
            if let Some(progress) = self.hud.feedback.progress(self.frame) {
                status.push((progress, ACCENT));
            }
        }
        let message = self
            .hud
            .feedback
            .message(self.now)
            .map(|(text, color, until)| (text.to_owned(), color, self.fade(until)));
        let urgent = self.frame.world.hp <= 30 || alerts.iter().any(|a| a.color == DANGER);
        let compact = area.width() < 640. || area.height() < 250.;
        let card = Card::select(self.frame, &self.view).map(|card| card.paint(ui, area, compact));
        // Stack the card above both corners on narrow screens. Alerts may span the full width below all three.
        let mut top = area;
        let mut side = area.width() * 0.54;
        let mut right = area;
        if let Some(rect) = card {
            if compact {
                top.min.y = rect.bottom() + 4.;
                right.min.y = top.min.y;
            } else {
                side = rect.left() - area.left() - 6.;
                right.min.x = rect.right() + 6.;
            }
        }
        let left = if survival.is_some() {
            side.min(256.)
        } else {
            text_width(ui, &hp, 16.).min(side)
        };
        right.min.x = right.left().max(area.left() + left + 6.);
        let left_rows = if survival.is_some() { 2 } else { 1 };
        // Reserve a separate row so even a rejection in the same frame keeps its full lifetime.
        if !urgent
            && self.view.capture == Capture::Captured
            && self.view.hint.is_none()
            && self.frame.connected
            && !self.frame.demo
            && !self.frame.seat_pending
            && !vitals::driving(self.frame)
            && self.hud.pit_until.is_none_or(|end| end > self.now)
            && exa_client_runtime::industry::narrow_pit(self.frame.world)
        {
            self.hud.pit_until.get_or_insert(self.now + 8.);
            status.push((
                self.view
                    .settings
                    .bindings
                    .hint("困在坑里？选方块，Space 跳起后右键垫脚，或挖台阶"),
                ACCENT,
            ));
        }
        let lines = self.clock_and_goal(right.width(), urgent);
        let top_rows = lines.len().max(left_rows);
        let extra = alerts.len() + status.len() + usize::from(message.is_some());
        let limit = area.center().y - 14.;
        let mut pitch = ((limit - top.top()) / (top_rows + extra) as f32).min(26.);
        let after_card = card.map_or(top.top(), |rect| rect.bottom() + 4.);
        if extra > 0 {
            pitch = pitch.min((limit - after_card) / extra as f32);
        }
        // Cap the compact review at four normal rows. Extra goal lines can share
        // their vertical space with the vitals without shrinking HP and food text.
        let top_height = (top_rows as f32 * pitch).min(4. * 26.);
        let left_height = top_height.min(left_rows as f32 * 26.);
        let rect = Rect::from_min_size(top.min, vec2(left, left_height - 2.));
        self.vitals(ui, rect, &hp, card.is_some() && compact);
        let width = lines
            .iter()
            .map(|(text, _)| text_width(ui, text, 15.))
            .fold(0., f32::max)
            .min(right.width());
        let rect = Rect::from_min_size(
            right.right_top() - vec2(width, 0.),
            vec2(width, (pitch * lines.len() as f32).min(top_height) - 2.),
        );
        self.plate(ui, rect);
        for (i, (text, color)) in lines.iter().enumerate() {
            reading(ui, row(rect, i, lines.len()), text, *color, 15.);
        }

        let mut y = (top.top() + top_height).max(after_card);
        for (text, color, alpha) in alerts
            .into_iter()
            .map(|a| (a.text, a.color, 1.))
            .chain(status.into_iter().map(|(text, color)| (text, color, 1.)))
            .chain(message)
        {
            let width = text_width(ui, &text, 15.).min(area.width()).min(480.);
            let rect = Rect::from_min_size(pos2(area.left(), y), vec2(width, pitch - 2.));
            self.notification(ui, rect, &text, color, alpha);
            y += pitch;
        }
    }

    fn clock_and_goal(&self, width: f32, urgent: bool) -> Vec<(String, Color32)> {
        let heading = readings::heading(self.frame, self.view.weather);
        let mut lines = vec![(heading, PAPER)];
        let goals = &self.hud.goals;
        let narrow = width < 235.;
        if goals.complete() && super::utility::eligible(self.frame) {
            let Some(n) = self.needs() else { return lines };
            let busy = self.view.craft_pending || vitals::care_blocker(self.frame).is_some();
            let toggle = if goals.folded {
                format!("F1 开局回顾 · {}", goals.daylight.phase())
            } else {
                "开局目标 5/5   F1 收起".into()
            };
            if narrow {
                lines.push((toggle, MUTED));
            } else {
                lines[0].0.push_str(&format!("    ·    {toggle}"));
            }
            if !goals.folded && !urgent && !busy {
                let steps = if narrow {
                    "移动 采木 背包 制板 制刀"
                } else {
                    "WASD 移动 → 左键采木 → Tab 背包 → C 制板 → 石刀"
                };
                let (state, action) = self.survival_plan(n);
                lines.push((self.view.settings.bindings.hint(steps), GOOD));
                lines.push((state, PAPER));
                lines.push((self.view.settings.bindings.hint(action), ACCENT));
            }
            return lines;
        }
        let Some(tip) = self.goal_tip() else {
            return lines;
        };
        let toggle = if goals.folded {
            tip.as_str()
        } else {
            "F1 收起"
        };
        if !narrow {
            lines[0].0.push_str(&format!("    ·    {toggle}"));
        }
        if goals.folded {
            if narrow {
                lines.push((tip, MUTED));
            }
            return lines;
        }
        let steps = goals.steps();
        let count = steps.iter().filter(|&&done| done).count();
        let title = format!("开局目标 {count}/{}", steps.len());
        if narrow {
            lines.push((format!("{title}  {toggle}"), MUTED));
        }
        if !urgent {
            lines.push((
                if narrow {
                    tip
                } else {
                    format!("{title}    {tip}")
                },
                ACCENT,
            ));
        } else if !narrow {
            lines.push((title, MUTED));
        }
        lines
    }

    fn vitals(&mut self, ui: &Ui, rect: Rect, hp: &str, compact: bool) {
        self.plate(ui, rect);
        let hp_value = self.frame.world.hp;
        let critical = hp_value <= 30;
        let meter = |mut cell: Rect, text: &str, value: f32, tint, fill| {
            cell.min.x += 4.;
            cell.max.x -= 4.;
            // Preserve the numeric readings when a stack of warnings leaves too little room for bars.
            if compact && cell.height() < 18. {
                return reading(ui, cell, text, tint, 15.);
            }
            let mut bar = cell;
            bar.min.y = cell.bottom() - 4.;
            bar.max.y -= 1.;
            ui.painter().rect_filled(bar, 1, BORDER);
            bar.max.x = bar.left() + bar.width() * value.clamp(0., 1.);
            if bar.is_positive() {
                ui.painter().rect_filled(bar, 1, fill);
            }
            cell.max.y = bar.top();
            reading(ui, cell, text, tint, 15.);
        };
        let needs = self.needs();
        meter(
            row(rect, 0, if needs.is_some() { 2 } else { 1 }),
            hp,
            hp_value as f32 / 100.,
            if critical { DANGER } else { PAPER },
            if critical { DANGER } else { GOOD },
        );
        if let Some(n) = needs {
            let strip = row(rect, 1, 2);
            let width = strip.width() / 3.;
            for (i, (label, value, tint)) in [
                ("饱食", n.food, vitals::supply(n.food).1),
                ("水分", n.water, vitals::supply(n.water).1),
                ("疲劳", n.fatigue, vitals::fatigue(n.fatigue).1),
            ]
            .into_iter()
            .enumerate()
            {
                let cell = Rect::from_min_size(
                    strip.min + vec2(i as f32 * width, 0.),
                    vec2(width, strip.height()),
                );
                meter(
                    cell,
                    &format!("{label} {}", readings::percent(value)),
                    f32::from(value) / 10000.,
                    tint,
                    if tint == PAPER { MUTED } else { tint },
                );
            }
        }
    }

    fn hotbar(&mut self, ui: &Ui, bar: Rect, pitch: f32, hint: &str) -> bool {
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
            let portion = stack.as_ref().and_then(|s| s.portion(self.needs()?));
            let repeated = chosen
                && stack.as_ref().is_some_and(|s| {
                    hint.contains(s.name.as_ref())
                        || portion.is_none()
                            && self
                                .hud
                                .feedback
                                .message(self.now)
                                .is_some_and(|(text, _, _)| text.contains(s.name.as_ref()))
                });
            let showing = chosen && (worn || !repeated && self.now < self.hud.feedback.held_until);
            let hover = self.view.capture == Capture::Free && ui.rect_contains_pointer(rect);
            if showing || hover {
                let text = stack.map_or_else(
                    || "空手".into(),
                    |s| {
                        let mut text = format!("{}  ·  {}", s.name, icons::detail(&s));
                        if let Some(p) = portion {
                            text.push_str(&format!("   {}", vitals::preview(p)));
                        }
                        text
                    },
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
            let r = centered(
                bar,
                bar.top() - pitch * above,
                text_width(ui, &text, 16.),
                pitch - 4.,
            );
            ui.painter().rect_filled(r, 5, INK);
            reading(ui, r, &text, if worn { DANGER } else { PAPER }, 16.);
        }
        caption
    }

    fn caption(&mut self, ui: &Ui, bar: Rect, pitch: f32, text: &str, worn: bool) {
        let rect = centered(
            bar,
            bar.top() - pitch,
            text_width(ui, text, 15.),
            pitch - 4.,
        );
        let alpha = if worn {
            1.
        } else {
            self.fade(self.hud.feedback.held_until)
        };
        self.notification(ui, rect, text, if worn { DANGER } else { PAPER }, alpha);
    }
}
