use super::{owns, Choice, Control, Pass, Press};
use crate::icons;
use crate::theme::{display, ACCENT, BORDER, DANGER, INK, MUTED, PAPER, SURFACE};
use egui::{
    vec2, Button, PointerButton, Rect, Response, RichText, ScrollArea, Stroke, Ui, UiBuilder,
};
use exa_client_runtime::{input::Panel, inventory::Chest};

impl Pass<'_> {
    /// Lay out each pass inside the HUD safe area without dispatching requests from this callback.
    pub fn show(&mut self, root: &mut Ui, area: Rect, hud: &crate::hud::Pass<'_, '_>) {
        let panel = self.panel();
        let area = root.clip_rect().intersect(area);
        if !self.active || !owns(panel) || area.width() < 40. || area.height() < 40. {
            return;
        }
        self.shown = true;
        #[cfg(test)]
        self.state.hits.clear();
        let slots = matches!(panel, Panel::Chest | Panel::Inventory);
        let height = match panel {
            Panel::RequestingChest => 200.,
            Panel::Chest => 548.,
            _ => 692.,
        };
        let tight = (slots || matches!(panel, Panel::Body | Panel::Tasks))
            && (area.width() < 530. || area.height() < 390.);
        let width = if panel == Panel::Chest { 1190. } else { 1016. };
        let size = area
            .shrink(if tight { 2. } else { 6. })
            .size()
            .min(vec2(width, height));
        let card = Rect::from_center_size(area.center(), size);
        let painter = root.painter_at(area);
        painter.rect_filled(area, 0, INK.gamma_multiply(0.56));
        painter.rect_filled(card, 9, INK);
        let inner = card.shrink(if tight { 4. } else { 12. });
        let mut child = root.new_child(
            UiBuilder::new()
                .id_salt(("inventory", self.state.epoch))
                .max_rect(inner),
        );
        child.set_clip_rect(inner);
        if slots {
            self.inventory(&mut child, inner);
        } else {
            let inline_title = if matches!(panel, Panel::Body | Panel::Tasks) {
                let (row, _) = child.allocate_exact_size(
                    vec2(inner.width(), if inner.height() < 460. { 33. } else { 42. }),
                    egui::Sense::hover(),
                );
                self.panel_tabs(&mut child, row)
            } else {
                false
            };
            ScrollArea::vertical()
                .min_scrolled_height(1.)
                .auto_shrink([false, false])
                .animated(false)
                .show(&mut child, |ui| {
                    ui.set_width((ui.available_width() - 14.).max(1.));
                    if panel == Panel::Tasks {
                        hud.tasks(ui);
                        return;
                    }
                    if panel == Panel::Body && inner.height() < 600. {
                        ui.spacing_mut().item_spacing.y = 4.;
                    }
                    ui.add_space(1.);
                    if !inline_title {
                        self.header(ui);
                    }
                    if let Some(message) = self.state.notice {
                        ui.colored_label(DANGER, message);
                    }
                    if !self.frame.world.container_error.is_empty() {
                        ui.colored_label(DANGER, &self.frame.world.container_error);
                    }
                    if let Some(n) = self.items.as_ref().and_then(|v| v.body()).map(|b| b.needs) {
                        if self.items.as_ref().is_some_and(|v| v.provision_pending()) {
                            ui.colored_label(ACCENT, "等待补给确认…");
                        } else if !n.feedback.is_empty() {
                            ui.colored_label(
                                ACCENT,
                                format!(
                                    "行动 #{}  {}",
                                    n.request_id,
                                    self.bindings.hint(&crate::vitals::receipt(&n.feedback))
                                ),
                            );
                        }
                    }
                    ui.separator();
                    match panel {
                        Panel::Body => self.body(ui),
                        Panel::RequestingChest => {
                            ui.colored_label(MUTED, "正在等待服务器确认。可按 Esc 取消。");
                        }
                        _ => unreachable!(),
                    }
                    ui.add_space(8.);
                });
        }
        if let Some(drag) = self.state.press.as_ref().and_then(|p| p.drag.as_ref()) {
            if let (Some(pos), Some(s)) = (
                root.input(|i| i.pointer.interact_pos()),
                self.items
                    .as_ref()
                    .and_then(|items| items.stack(drag.source())),
            ) {
                icons::badge(&painter, area, pos, &s, drag.quantity());
            }
        }
        if root.ctx().current_pass_index() == 0 {
            if root.input(|i| i.pointer.any_released()) {
                self.state.press = None;
            }
            if self.choice.is_some() {
                root.ctx().request_repaint();
            }
        }
    }

    fn header(&mut self, ui: &mut Ui) {
        let panel = self.panel();
        let title = match panel {
            Panel::Body => "身体状况",
            Panel::RequestingChest => "正在打开容器",
            _ => unreachable!(),
        };
        ui.horizontal_wrapped(|ui| {
            ui.label(RichText::new(title).font(display(24.)).color(PAPER));
            if panel == Panel::Body {
                if !self.frame.demo {
                    ui.colored_label(ACCENT, format!("生命  {} / 100", self.frame.world.hp));
                }
                return;
            }
            let close = if let Some(action) = self.items.as_ref().and_then(|v| v.close()) {
                Choice::Submit(action)
            } else {
                Choice::Page(Panel::None)
            };
            self.button(ui, "关闭", Control::Page(Panel::None), Some(close), false);
        });
        if let Some(Chest::Open(p) | Chest::Waiting(p)) =
            self.items.as_ref().and_then(|v| v.chest())
        {
            ui.colored_label(MUTED, format!("位置  {}，{}，{}", p[0], p[1], p[2]));
        }
    }

    pub(super) fn button(
        &mut self,
        ui: &mut Ui,
        label: &str,
        control: Control,
        choice: Option<Choice>,
        accent: bool,
    ) {
        let selected = accent && choice.is_some();
        let button = Button::new(RichText::new(label).color(if selected { INK } else { PAPER }))
            .fill(if selected { ACCENT } else { SURFACE })
            .stroke(Stroke::new(1., BORDER))
            .wrap();
        let response = ui.add_enabled(choice.is_some(), button);
        self.track(control, &response, choice);
    }

    pub(super) fn track(&mut self, control: Control, response: &Response, choice: Option<Choice>) {
        #[cfg(test)]
        self.state.hits.push((control, response.interact_rect));
        let ctx = &response.ctx;
        if ctx.current_pass_index() != 0 || self.choice.is_some() {
            return;
        }
        let cell = matches!(control, Control::Cell(_));
        let primary = PointerButton::Primary;
        let secondary = PointerButton::Secondary;
        let pressed = ctx.input(|i| {
            [primary, secondary]
                .into_iter()
                .find(|&b| i.pointer.button_pressed(b))
        });
        if let Some(button) = pressed.filter(|_| response.contains_pointer() && response.enabled())
        {
            let mut choice = choice;
            let mut drag = None;
            if let Control::Cell(slot) = control {
                use exa_client_runtime::inventory::Click;
                let Some(items) = &self.items else { return };
                let quick = ctx.input(|i| {
                    i.events.iter().any(|event| matches!(
                        event, egui::Event::PointerButton { button: b, pressed: true, modifiers, .. }
                            if *b == button && modifiers.shift
                    ))
                });
                let click = if quick {
                    Click::Quick
                } else if button == secondary {
                    Click::Right
                } else {
                    drag = match items.held() {
                        Some(held) if held.source() == slot => Some(held.clone()),
                        Some(_) => None,
                        None => items.drag(slot),
                    };
                    Click::Left
                };
                choice = items.click(slot, click).map(Choice::Submit);
            } else if button != primary {
                return;
            }
            self.state.press = Some(Press {
                control,
                button,
                choice,
                drag,
            });
        }
        let Some(press) = &self.state.press else {
            return;
        };
        if !ctx.input(|i| i.pointer.button_released(press.button)) {
            return;
        }
        if cell && press.drag.is_some() && control != press.control && response.contains_pointer() {
            let press = self.state.press.take().unwrap();
            if let (Some(items), Some(drag), Control::Cell(slot)) =
                (&self.items, press.drag, control)
            {
                self.choice = Some(
                    items
                        .drop_on(drag, slot)
                        .map_or(Choice::Unavailable, Choice::Submit),
                );
            }
        } else if control == press.control && response.clicked_by(press.button) {
            self.choice = self.state.press.take().unwrap().choice;
        }
    }

    pub(super) fn reveal(&mut self, control: Control, response: &Response) {
        if self.state.focus != Some(control) {
            response.scroll_to_me(None);
            self.state.focus = Some(control);
        }
    }
}
