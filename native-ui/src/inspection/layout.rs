use super::{
    controls::{Button, Controls, Drawing},
    model, readings, report, theme, Kind, Mode, Pass, Row, ThermalSettings, View,
};
use egui::{vec2, Rect, RichText, ScrollArea, TextEdit, Ui, UiBuilder};

pub(super) fn current_opening(ui: &mut Ui, label: &str) -> egui::Response {
    ui.add(
        egui::Button::new(RichText::new(format!("当前 {label}")).color(theme::GOOD))
            .min_size(vec2(0., 36.))
            .fill(theme::SURFACE)
            .sense(egui::Sense::hover()),
    )
}

pub(super) fn parse(draft: &ThermalSettings, text: &str) -> Option<ThermalSettings> {
    let mut update = draft.clone();
    let value = text.trim().parse::<f64>().ok()?;
    match draft.mode {
        Mode::Manual => update.duty_fraction = value / 100.,
        Mode::OutletTemperature => update.target_temperature_k = value,
        Mode::Off => return None,
    }
    update.valid().then_some(update)
}

impl<T: Clone + PartialEq> Drawing<T> {
    pub fn layout(
        root: &mut Ui,
        area: Rect,
        pass: &Pass<'_, T>,
        view: &View<'_>,
        previous: Option<&Self>,
    ) -> Self {
        let page = &pass.page;
        let c = &page.controls;
        let mut draw = Self {
            hits: vec![],
            click: None,
            number: previous.map_or_else(|| page.number.clone(), |d| d.number.clone()),
            offset: 0.,
            height: 0.,
        };
        let rect = Rect::from_center_size(area.center(), area.size().min(vec2(690., 760.)));
        let inner = rect.shrink(10.);
        if !inner.is_positive() {
            return draw;
        }
        let mut ui = root.new_child(UiBuilder::new().max_rect(inner).id_salt("inspection"));
        ui.set_clip_rect(rect);
        ui.painter().rect_filled(rect, 8, theme::INK);
        let fixed = inner.height() > 170. && inner.width() > 255.;
        if fixed {
            draw.header(&mut ui, c);
        }
        // Keep device identity at normal size. Scroll long names with content to preserve controls.
        let title = format!(
            "{}  #{}   ·   修订 {}",
            view.name, view.device.id, view.device.revision
        );
        let font = theme::display(19.);
        let pinned = fixed
            && ui
                .painter()
                .layout_no_wrap(title.clone(), font.clone(), theme::ACCENT)
                .size()
                .x
                <= inner.width();
        let title = RichText::new(title).font(font);
        if pinned {
            ui.colored_label(theme::ACCENT, title.clone());
        }
        let mut scroll = ScrollArea::vertical()
            .min_scrolled_height(0.)
            .auto_shrink(false)
            .animated(false);
        if let Some(offset) = c.jump {
            scroll = scroll.vertical_scroll_offset(offset);
        }
        let result = scroll.show(&mut ui, |ui| {
            ui.set_max_width((ui.available_width() - 16.).max(1.));
            if !fixed {
                draw.header(ui, c);
            }
            if !pinned {
                ui.colored_label(theme::ACCENT, title);
            }
            readings::dashboard(ui, view, pass.v5);
            if let Some(warning) = page.notice {
                ui.colored_label(theme::DANGER, warning);
            }
            if let Some((color, text)) = readings::feedback(view.feedback) {
                ui.colored_label(color, text);
            }
            if !view.error.is_empty() {
                ui.colored_label(theme::MUTED, format!("会话提示　{}", view.error));
            }
            if let Some(extra) = &pass.extra {
                for row in &extra.rows {
                    match row {
                        Row::Note(text) => {
                            ui.label(text);
                        }
                        Row::Warning(text) => {
                            ui.colored_label(theme::DANGER, text);
                        }
                        Row::Button { label, action } => {
                            draw.button(ui, c, label, action.clone().map(Button::Extra));
                        }
                    }
                }
            }
            if let Some(panel) = &pass.panel {
                draw.actions(ui, c, panel, page.editor_epoch);
            }
            report::show(ui, view);
            if pass.v5 {
                let label = if page.details {
                    "收起详情"
                } else {
                    "展开详情"
                };
                draw.button(ui, c, label, Some(Button::Details));
            }
            if !pass.v5 || page.details {
                readings::details(ui, view);
                // Allow pixel rounding for the final internal energy line.
                if pass.v5 && view.device.kind == Kind::Tank && !view.device.contents.is_empty() {
                    ui.expand_to_include_y(ui.min_rect().bottom() + 1.);
                }
            }
        });
        draw.offset = result.state.clamped_offset().y;
        draw.height = result.inner_rect.height();
        if let Some(first) = previous {
            draw.click.clone_from(&first.click);
        }
        draw
    }

    fn header(&mut self, ui: &mut Ui, c: &Controls<T>) {
        ui.horizontal_wrapped(|ui| {
            ui.heading("设备检查");
            self.button(ui, c, "关闭  Esc", Some(Button::Close));
            if ui.available_width() >= 295. {
                ui.colored_label(theme::MUTED, "Tab 切换　Enter 选择　PgUp / PgDn 翻页");
            }
        });
    }

    fn actions(&mut self, ui: &mut Ui, c: &Controls<T>, p: &model::Inspection<'_>, epoch: u64) {
        let d = p.device;
        match d.kind {
            Kind::Pump => {
                ui.horizontal_wrapped(|ui| {
                    let label = if d.enabled { "停止泵" } else { "启动泵" };
                    self.process(ui, c, label, p.toggle_pump());
                    self.process(ui, c, "反转泵向", p.reverse_pump());
                });
            }
            Kind::Valve => {
                ui.horizontal_wrapped(|ui| {
                    for (i, label) in ["全关", "25%", "50%", "75%", "全开"]
                        .into_iter()
                        .enumerate()
                    {
                        let fraction = i as f64 / 4.;
                        if d.opening == fraction {
                            current_opening(ui, label);
                        } else {
                            self.process(ui, c, label, p.valve(fraction));
                        }
                    }
                });
            }
            _ => {}
        }
        if d.kind.has_thermal_control() {
            self.thermal(ui, c, p, epoch);
        }
        if d.kind.is_process_unit() {
            let label = if d.unit_enabled {
                "停止单元"
            } else {
                "启用单元"
            };
            self.process(
                ui,
                c,
                label,
                p.toggle_unit().filter(|_| self.number.is_none()),
            );
        }
        if let Some((label, _)) = report::scope(d.kind) {
            ui.separator();
            self.process(
                ui,
                c,
                label,
                p.check_assembly().filter(|_| self.number.is_none()),
            );
        }
    }

    fn thermal(&mut self, ui: &mut Ui, c: &Controls<T>, p: &model::Inspection<'_>, epoch: u64) {
        ui.separator();
        let Some(draft) = p.draft else {
            ui.colored_label(theme::DANGER, "热控设置不可用");
            return;
        };
        let s = &draft.settings;
        ui.colored_label(theme::ACCENT, format!("热控草稿　{}", readings::setting(s)));
        if draft.revision != p.device.revision {
            ui.colored_label(theme::DANGER, "设备修订已变化，请重新读取当前设置。");
        } else {
            ui.horizontal_wrapped(|ui| {
                for (mode, label) in [
                    (Mode::Off, "换热关闭"),
                    (Mode::Manual, "手动换热"),
                    (Mode::OutletTemperature, "目标温度"),
                ] {
                    let mut next = s.clone();
                    next.mode = mode;
                    let action = p
                        .edit_thermal(next)
                        .filter(|_| mode != s.mode && self.number.is_none());
                    self.process(ui, c, label, action);
                }
            });
            if s.mode != Mode::Off {
                let (title, current) = if s.mode == Mode::Manual {
                    ("手动比例（0–100 %）", s.duty_fraction * 100.)
                } else {
                    let title = match p.device.kind {
                        Kind::Reboiler => "持液温度（250–600 K）",
                        Kind::Condenser => "工艺出口温度（250–600 K）",
                        _ => "A 侧出口温度（250–600 K）",
                    };
                    (title, s.target_temperature_k)
                };
                ui.label(title);
                self.editor(ui, c, current, !p.busy(), epoch);
                if let Some(text) = &self.number {
                    let action = parse(s, text).and_then(|v| p.edit_thermal(v));
                    if action.is_none() {
                        ui.colored_label(theme::DANGER, "请输入范围内的数字，或重读设置放弃编辑。");
                    }
                    self.process(ui, c, "写入草稿", action);
                }
            }
        }
        ui.horizontal_wrapped(|ui| {
            self.process(
                ui,
                c,
                "应用热控设定",
                p.apply_thermal().filter(|_| self.number.is_none()),
            );
            self.process(ui, c, "重读当前设置", p.reload_thermal());
        });
    }

    pub(super) fn editor(
        &mut self,
        ui: &mut Ui,
        c: &Controls<T>,
        current: f64,
        enabled: bool,
        epoch: u64,
    ) {
        let id = ui.make_persistent_id(("thermal", epoch));
        if enabled && c.focus == Some(Button::Number) {
            ui.ctx().memory_mut(|m| m.request_focus(id));
        } else {
            ui.ctx().memory_mut(|m| m.surrender_focus(id));
        }
        let mut value = self.number.clone().unwrap_or_else(|| current.to_string());
        let response = ui.add_enabled(
            enabled,
            TextEdit::singleline(&mut value)
                .id(id)
                .char_limit(32)
                .desired_width(196.),
        );
        if enabled {
            if response.changed() {
                self.number = Some(value);
            }
            self.record(ui, response, Button::Number, c);
        }
    }
}
