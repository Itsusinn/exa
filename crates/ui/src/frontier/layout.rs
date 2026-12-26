use super::{theme, Action, Control, Drawing, Frontier, Panel, Status, Subject, Tab};
use egui::{vec2, Color32, PointerButton, Rect, RichText, ScrollArea, Stroke, Ui, UiBuilder};
use exa_client_runtime::frontier::{Button, Target};
use exa_protocol::vehicle::{VehicleAction, VehicleOperation};

fn title(panel: &Panel) -> &'static str {
    match panel.subject {
        Subject::Nearby => "附近",
        Subject::Placement(_) => "放置车架",
        Subject::Aim(Target::Resident(_)) => "附近居民",
        Subject::Aim(Target::Vehicle(_)) => "附近车辆",
        Subject::Dialogue(_) => "交易与求援",
        Subject::Driving(_) => "驾驶",
        Subject::Garage(_) => match panel.tab {
            Tab::Home => "车辆检查",
            Tab::Service => "装配与维护",
            Tab::Cargo => "货箱",
            Tab::Slot(_) => "货物存取",
            Tab::Confirm(_) => "弃油后无法找回",
        },
    }
}

fn feedback(name: &str, status: &Status) -> Option<(Color32, String)> {
    Some(match status {
        Status::Idle => return None,
        Status::Waiting(id) => (theme::ACCENT, format!("等待{name}回执  #{id}")),
        Status::Completed(id, text) => (theme::GOOD, format!("{name} #{id}  成功  {text}")),
        Status::Rejected(id, text) => (theme::DANGER, format!("{name} #{id}  拒绝  {text}")),
        Status::Unsent => (theme::DANGER, format!("{name}请求未发送，请重试。")),
    })
}

fn message(ui: &mut Ui, name: &str, status: &Status) {
    if let Some((color, text)) = feedback(name, status) {
        ui.colored_label(color, text);
    }
}

fn discard(action: Action) -> bool {
    matches!(
        action,
        Action::Vehicle(VehicleAction::Operate {
            operation: VehicleOperation::DiscardFuel { .. },
            ..
        })
    )
}

fn allowed(tab: Tab, action: Action) -> bool {
    !discard(action) || matches!(tab, Tab::Confirm(original) if Action::Vehicle(original) == action)
}

impl Drawing {
    fn button(&mut self, ui: &mut Ui, state: &Frontier, key: Control, text: &str) {
        let focused = state.controls.focus == Some(key);
        let danger = matches!(key, Control::Press(_, a) if discard(a));
        let caution = matches!(key, Control::Press(_, Action::Open(Tab::Confirm(_))));
        let color = if danger {
            theme::INK
        } else if caution {
            theme::DANGER
        } else {
            theme::PAPER
        };
        let width = if ui.layout().is_vertical() {
            ui.available_width()
        } else {
            0.
        };
        let mut button = egui::Button::new(RichText::new(text).color(color))
            .wrap()
            .min_size(vec2(width, 36.));
        if danger {
            button = button.fill(theme::DANGER);
        }
        if focused {
            let edge = if danger { theme::PAPER } else { theme::ACCENT };
            button = button.stroke(Stroke::new(2., edge));
        }
        let response = ui.add(button);
        let hit = response.rect.intersect(ui.clip_rect());
        self.hits.push((key, hit));
        if focused && state.controls.reveal {
            response.scroll_to_me(None);
        }
        if response.clicked_by(PointerButton::Primary)
            && response
                .interact_pointer_pos()
                .is_some_and(|p| hit.contains(p))
            && !(danger && response.double_clicked())
        {
            self.click = Some(key);
        }
    }

    fn choices(&mut self, ui: &mut Ui, state: &Frontier, panel: &Panel, buttons: &[Button]) {
        for button in buttons {
            let action = button.action();
            if !allowed(panel.tab, action) {
                continue;
            }
            if discard(action) {
                ui.separator();
                ui.colored_label(theme::DANGER, &panel.description);
            }
            let key = Control::Press(button.ticket, action);
            self.button(ui, state, key, &button.label);
        }
    }

    fn header(&mut self, ui: &mut Ui, state: &Frontier) {
        ui.horizontal_wrapped(|ui| {
            ui.heading("车辆与居民");
            self.button(ui, state, Control::Close, "收起  V / Esc");
            if ui.available_width() > 310. {
                ui.colored_label(theme::MUTED, "Tab 或方向键选择　Enter 确认");
            }
        });
    }

    fn actions(&mut self, ui: &mut Ui, state: &Frontier, panel: &Panel) {
        let confirm = matches!(panel.tab, Tab::Confirm(_));
        let color = if confirm {
            theme::DANGER
        } else {
            theme::ACCENT
        };
        ui.colored_label(color, RichText::new(title(panel)).font(theme::display(18.)));
        if let Some(text) = state.notice {
            ui.colored_label(theme::DANGER, text);
        }
        if !confirm {
            ui.label(&panel.description);
        }
        let feedback = state.feedback();
        message(ui, "车辆", &feedback.vehicle);
        message(ui, "居民", &feedback.resident);
        self.choices(ui, state, panel, &panel.actions);
    }

    fn tracking(&mut self, ui: &mut Ui, state: &Frontier, panel: &Panel) {
        // The first row shows totals and reputation for both factions. Preserve reading position by stable resident ID.
        let mut summary = panel.summary.lines();
        ui.colored_label(theme::ACCENT, summary.next().unwrap_or_default());
        message(ui, "追踪", &state.feedback().page);
        self.choices(ui, state, panel, &panel.pages);
        for (row, line) in panel.tracking.rows.iter().zip(summary) {
            let key = Control::Row(row.id);
            let focused = state.controls.focus == Some(key);
            let color = if focused { theme::ACCENT } else { theme::PAPER };
            let response = ui
                .scope(|ui| {
                    ui.set_min_size(vec2(ui.available_width(), 30.));
                    ui.colored_label(color, line);
                })
                .response;
            if focused && state.controls.reveal {
                response.scroll_to_me(None);
            }
            self.hits
                .push((key, response.rect.intersect(ui.clip_rect())));
        }
    }

    pub fn layout(&mut self, parent: &mut Ui, area: Rect, state: &Frontier, panel: &Panel) {
        let split = area.width() >= 780. && (area.height() < 540. || panel.tracking.rows.len() > 2);
        let width = if split { 920. } else { 514. };
        let size = area.size().min(vec2(width, 790.));
        let rect = Rect::from_min_size(area.right_center() - vec2(size.x, size.y * 0.5), size);
        let inner = rect.shrink(10.);
        if inner.width() < 48. || inner.height() < 68. {
            return;
        }
        let mut ui = parent.new_child(UiBuilder::new().max_rect(inner).id_salt("frontier"));
        ui.set_clip_rect(rect);
        ui.painter().rect_filled(rect, 8, theme::INK);
        let compact = inner.width() < 272. || inner.height() < 220.;
        if !compact {
            self.header(&mut ui, state);
        }
        let mut left = ui.available_rect_before_wrap();
        let mut right = left;
        if split {
            left.max.x = left.center().x - 4.;
            right.min.x = left.right() + 8.;
        } else {
            let ratio = if panel.tracking.rows.len() > 2 {
                0.54
            } else {
                0.64
            };
            left.max.y = left.top() + (left.height() - 8.) * ratio;
            right.min.y = left.bottom() + 8.;
        }
        for (i, pane) in [left, right].into_iter().enumerate() {
            ui.painter().rect_filled(pane, 5, theme::SURFACE);
            let mut child = ui.new_child(UiBuilder::new().max_rect(pane.shrink(6.)).id_salt(i));
            child.set_clip_rect(pane);
            let mut scroll = ScrollArea::vertical()
                .auto_shrink(false)
                .min_scrolled_height(0.)
                .animated(false);
            if state.controls.top[i] {
                scroll = scroll.vertical_scroll_offset(0.);
            }
            let output = scroll.show(&mut child, |ui| {
                ui.set_max_width((ui.available_width() - 14.).max(1.));
                if i == 0 {
                    if compact {
                        self.header(ui, state);
                    }
                    self.actions(ui, state, panel);
                } else {
                    self.tracking(ui, state, panel);
                }
            });
            self.offsets[i] = output.state.clamped_offset().y;
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn only_the_displayed_discard_can_appear_on_confirmation() {
        use exa_protocol::vehicle::VehicleTarget;
        let discard =
            |id, revision, inventory_revision, expected_millijoules| VehicleAction::Operate {
                target: VehicleTarget { id, revision },
                inventory_revision,
                operation: VehicleOperation::DiscardFuel {
                    expected_millijoules,
                },
            };
        let original = discard(10, 2, 3, 87);
        let confirm = Tab::Confirm(original);
        assert!(allowed(confirm, Action::Vehicle(original)));
        assert!(allowed(confirm, Action::Open(Tab::Service)));
        assert!(!allowed(Tab::Service, Action::Vehicle(original)));
        for new in [
            discard(11, 2, 3, 87),
            discard(10, 3, 3, 87),
            discard(10, 2, 4, 87),
            discard(10, 2, 3, 88),
        ] {
            assert!(!allowed(confirm, Action::Vehicle(new)));
        }
    }

    #[test]
    fn receipts_keep_source_result_and_reason_separate() {
        assert!(
            feedback("追踪", &Status::Idle).is_none(),
            "Idle tracking showed feedback"
        );
        for (source, status, color, phrase) in [
            (
                "车辆",
                Status::Waiting(4),
                theme::ACCENT,
                "等待车辆回执  #4",
            ),
            (
                "居民",
                Status::Rejected(2, "缺木板".into()),
                theme::DANGER,
                "拒绝  缺木板",
            ),
            (
                "追踪",
                Status::Completed(7, "追踪已更新".into()),
                theme::GOOD,
                "成功  追踪已更新",
            ),
            ("车辆", Status::Unsent, theme::DANGER, "请求未发送"),
        ] {
            let (tint, text) = feedback(source, &status).unwrap();
            assert_eq!(tint, color);
            assert!(text.contains(source) && text.contains(phrase));
        }
    }
}
