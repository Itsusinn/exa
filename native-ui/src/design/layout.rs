use super::{
    controls::Section, fields::LABELS, profile, theme, Button, ColumnDesign, Designer, Drawing,
    Fields, Panel, Phase, Rect, Report, Ui,
};
use egui::{vec2, ScrollArea, TextEdit, UiBuilder};

impl Designer {
    pub(super) fn draw(
        &mut self,
        parent: &mut Ui,
        area: Rect,
        draft: &ColumnDesign,
        report: &Report<'_>,
        available: super::Available,
        first: Option<Drawing>,
    ) -> Option<Drawing> {
        let area = area.intersect(parent.clip_rect());
        let rect = Rect::from_center_size(area.center(), area.size().min(vec2(1120., 900.)));
        let body = rect.shrink(12.);
        // Leave space for pixel snapping at fractional UI scales.
        let content = body.shrink(1.);
        if !content.is_positive() {
            return None;
        }
        parent.painter_at(area).rect_filled(rect, 8, theme::INK);
        let mut ui = parent.new_child(
            UiBuilder::new()
                .max_rect(content)
                .id_salt(("binary-design", self.epoch)),
        );
        ui.set_clip_rect(body);
        if content.height() < 530. {
            ui.spacing_mut().item_spacing.y = 4.;
        }
        let mut draw = Drawing::new(&ui, &self.controls);
        let mut scroll = ScrollArea::vertical()
            .min_scrolled_height(0.)
            .auto_shrink(false)
            .animated(false);
        if let Some(offset) = draw.change {
            scroll = scroll.vertical_scroll_offset(offset);
        }
        let fields = self.fields.as_mut()?;
        let output = scroll.show(&mut ui, |ui| {
            ui.set_max_width((ui.available_width() - 16.).max(1.));
            draw.anchor(ui, Section::Inputs);
            ui.horizontal_wrapped(|ui| {
                ui.heading("二元蒸馏设计器");
                ui.colored_label(
                    theme::MUTED,
                    "正丁烷 / 正戊烷 · 恒压稳态 · 理想级 PR78 · 不取用世界物料",
                );
            });
            ui.label("F6 下一项　Shift + F6 上一项　PgUp / PgDn 翻页　Esc 返回");
            draw.inputs(ui, fields, draft);
            let value = fields.read(draft);
            let ready = value.as_ref() == Some(draft);
            if let Some(d) = &value {
                ui.colored_label(
                    theme::GOOD,
                    format!(
                        "塔径 {} m · 塔高 {} m　塔径只影响建造",
                        d.diameter,
                        d.size()[1]
                    ),
                );
            } else {
                ui.colored_label(
                    theme::DANGER,
                    "请补全范围内的参数，板数、板号和塔径须为整数。",
                );
            }
            ui.horizontal_wrapped(|ui| {
                let file_ready = ready && self.pending.is_none();
                draw.button(ui, "保存设计", Button::Save, file_ready);
                draw.button(ui, "导入设计", Button::Import, file_ready);
                draw.button(ui, "用于建造", Button::Apply, ready && available.apply);
                let calculate = if report.phase == Phase::Ready {
                    "计算设计"
                } else {
                    "重新计算"
                };
                draw.button(
                    ui,
                    calculate,
                    Button::Calculate,
                    ready && available.calculate,
                );
                draw.button(ui, "取消计算", Button::Cancel, available.cancel);
                draw.button(ui, "工艺示意", Button::Jump(Section::Profile), true);
                draw.button(
                    ui,
                    "逐级数据与复核",
                    Button::Jump(Section::Table),
                    profile::published(report).is_some(),
                );
                draw.button(ui, "返回游戏", Button::Leave(Panel::None), true);
            });
            if let Some(pending) = &self.pending {
                ui.colored_label(theme::MUTED, pending.progress());
            }
            ui.colored_label(
                theme::MUTED,
                "两种塔共用结构，建造无需计算收敛。含塔管组暂停运行，已建设备不受影响。",
            );
            if !self.notice.is_empty() {
                ui.colored_label(theme::ACCENT, &self.notice);
            }
            ui.separator();
            draw.anchor(ui, Section::Profile);
            status(ui, report);
            profile::show(ui, &mut draw, report, value.as_ref(), self.selected);
            draw.button(ui, "编辑参数", Button::Jump(Section::Inputs), true);
        });
        draw.offset = output.state.clamped_offset().y;
        draw.height = output.inner_rect.height();
        if let Some(first) = first {
            draw.click = first.click;
            draw.changed |= first.changed;
        }
        Some(draw)
    }
}

impl Drawing {
    fn inputs(&mut self, ui: &mut Ui, fields: &mut Fields, draft: &ColumnDesign) {
        let group = |draw: &mut Self, ui: &mut Ui, fields: &mut Fields, group: usize| {
            ui.separator();
            ui.colored_label(
                theme::ACCENT,
                ["塔体与操作", "单股进料", "分离与建造"][group],
            );
            for i in group * 3..group * 3 + 3 {
                draw.field(ui, fields, draft, i);
            }
        };
        if ui.available_width() >= 750. {
            ui.columns(3, |columns| {
                for (i, column) in columns.iter_mut().enumerate() {
                    group(self, column, fields, i);
                }
            });
        } else {
            for i in 0..3 {
                group(self, ui, fields, i);
            }
        }
    }

    fn field(&mut self, ui: &mut Ui, fields: &mut Fields, draft: &ColumnDesign, i: usize) {
        if i == 1 {
            ui.label(format!("进料板　1–{}（从塔顶数）", fields.0[0]));
        } else {
            ui.label(LABELS[i]);
        }
        ui.horizontal_wrapped(|ui| {
            self.button(
                ui,
                "−",
                Button::Step(i, false),
                fields.step(i, false, draft).is_some(),
            );
            // Reserve both step buttons, spacing and editor margins on the same line.
            let width = (ui.available_width() - 100.).clamp(60., 210.);
            let response = ui.add(
                TextEdit::singleline(&mut fields.0[i])
                    .id_salt(("parameter", i))
                    .desired_width(width)
                    .char_limit(48),
            );
            if response.changed() && i == 0 {
                fields.link_feed();
            }
            self.record(ui, Button::Field(i), response);
            self.button(
                ui,
                "+",
                Button::Step(i, true),
                fields.step(i, true, draft).is_some(),
            );
        });
    }
}

fn status(ui: &mut Ui, report: &Report<'_>) {
    let (color, title) = match report.phase {
        Phase::Ready => (theme::MUTED, "尚未计算"),
        Phase::Queued => (theme::ACCENT, "已提交，等待计算"),
        Phase::Running => (theme::ACCENT, "正在计算…"),
        Phase::WaitingForCancel => (theme::ACCENT, "等待取消请求入队，请稍后重试"),
        Phase::Cancelled => (theme::MUTED, "计算已取消"),
        Phase::Rejected => (theme::DANGER, "请求未执行"),
        Phase::Failed => (theme::DANGER, "未得到有效设计"),
        Phase::Completed => (theme::GOOD, "计算完成"),
    };
    let id = report
        .request_id
        .map(|n| format!(" · 请求 {n}"))
        .unwrap_or_default();
    ui.colored_label(color, format!("{title}{id}"));
    if let Some(reason) = report.explanation() {
        ui.label(reason);
    }
    if !report.message.is_empty() {
        ui.label(format!("诊断：{}", report.message));
    }
    if !report.local.is_empty() && report.local != report.message {
        ui.colored_label(theme::ACCENT, report.local);
    }
}
