//! Use one result for plots, selected stage, table and audit. Draft diagrams have no measurements.
use super::{controls::Section, theme, Button, ColumnDesign, Drawing, Phase, Report, Ui};
use egui::{pos2, vec2, Align2, FontId, Pos2, Rect, RichText, Sense, Stroke};
use exa_protocol::{DistillationResult as ResultData, DistillationSpec as Spec, DistillationStage};

pub(super) fn published<'a>(report: &Report<'a>) -> Option<&'a ResultData> {
    report
        .result
        .filter(|r| report.phase == Phase::Completed && r.valid())
}

pub(super) fn show(
    ui: &mut Ui,
    draw: &mut Drawing,
    report: &Report<'_>,
    draft: Option<&ColumnDesign>,
    selected: usize,
) {
    let Some(r) = published(report) else {
        if let Some(d) = draft {
            ui.colored_label(theme::MUTED, "草稿示意 · 从塔顶向下编号，无计算读数");
            ui.horizontal_wrapped(|ui| {
                ui.label("全凝器 →");
                for i in 1..=d.spec.trays {
                    ui.label(format!("{} →", stage_name(&d.spec, i)));
                }
                ui.label("再沸器");
            });
        }
        return;
    };
    let stale = report.outdated || draft.is_none_or(|d| d.spec != r.spec);
    let label = if stale {
        "参数已修改 · 图表与复核仍显示上次结果"
    } else {
        "结果匹配当前参数"
    };
    let color = if stale { theme::DANGER } else { theme::GOOD };
    let index = selected.min(r.stages.len() - 1);
    ui.colored_label(color, label);
    if ui.available_width() >= 820. {
        ui.columns(2, |cols| {
            plot(&mut cols[0], draw, r, index);
            summary(&mut cols[1], r);
        });
    } else {
        plot(ui, draw, r, index);
        summary(ui, r);
    }
    ui.separator();
    draw.anchor(ui, Section::Table);
    ui.heading("逐级数据与复核");
    ui.colored_label(color, label);
    table(ui, draw, r, index);
    ui.colored_label(
        theme::ACCENT,
        format!("独立复核 · 最大残差 · 迭代 {} 次", r.iterations),
    );
    ui.label(format!(
        "组分 {:.4e} mol/s　能量 {:.4e} W　相平衡 {:.4e}",
        r.max_component_residual_mol_s, r.max_energy_residual_w, r.max_equilibrium_residual
    ));
    ui.colored_label(theme::MUTED, "仅适用于本次理想级模型和有限物性范围。");
}

pub(super) fn stage_name(s: &Spec, n: u8) -> String {
    if n > s.trays {
        "再沸器".into()
    } else if n == s.feed_tray {
        format!("进料 {n}")
    } else {
        format!("第 {n} 板")
    }
}

fn reading(s: &Spec, t: &DistillationStage) -> String {
    format!(
        "{} · {:.2} K　液相 x {:.6}　气相 y {:.6}\n液流 {:.6} mol/s　汽流 {:.6} mol/s",
        stage_name(s, t.number),
        t.temperature_k,
        t.liquid_butane_fraction,
        t.vapor_butane_fraction,
        t.liquid_mol_s,
        t.vapor_mol_s
    )
}

pub(super) fn temperature(t: f64, low: f64, high: f64) -> f32 {
    if high == low {
        0.5
    } else {
        ((t - low) / (high - low)).clamp(0., 1.) as f32
    }
}

fn plot(ui: &mut Ui, draw: &mut Drawing, r: &ResultData, index: usize) {
    let (low, high) = r.stages.iter().fold((f64::MAX, f64::MIN), |(lo, hi), t| {
        (lo.min(t.temperature_k), hi.max(t.temperature_k))
    });
    ui.colored_label(theme::ACCENT, "塔顶 · 全凝器　↓　点击选级，↑ ↓ 切换");
    ui.horizontal_wrapped(|ui| {
        ui.label(format!("温度 {low:.2}–{high:.2} K"));
        ui.colored_label(theme::GOOD, "正丁烷 x 液相");
        ui.colored_label(theme::ACCENT, "y 气相　0–1");
    });
    let width = ui.available_width();
    let pitch = 30.;
    let (chart, _) =
        ui.allocate_exact_size(vec2(width, pitch * r.stages.len() as f32), Sense::hover());
    let painter = ui.painter_at(chart);
    painter.rect_filled(chart, 5, theme::SURFACE);
    let start = chart.left() + 72_f32.min(width * 0.4);
    let span = ((chart.right() - start - 16.) * 0.5).max(1.);
    let split = start + span + 8.;
    painter.vline(split, chart.y_range(), Stroke::new(1., theme::BORDER));
    let mut previous: Option<[Pos2; 3]> = None;
    for (i, t) in r.stages.iter().enumerate() {
        let row = Rect::from_min_size(chart.min + vec2(0., pitch * i as f32), vec2(width, pitch));
        let response = ui.interact(row, ui.scope_id().with(("profile", i)), Sense::click());
        if i == index || response.hovered() {
            painter.rect_filled(row, 3, theme::HOVER);
        }
        let y = row.center().y;
        let feed = t.number == r.spec.feed_tray;
        painter.text(
            pos2(row.left() + 6., y),
            Align2::LEFT_CENTER,
            stage_name(&r.spec, t.number),
            FontId::proportional(14.),
            if feed { theme::ACCENT } else { theme::PAPER },
        );
        let points = [
            pos2(start + span * temperature(t.temperature_k, low, high), y),
            pos2(split + 4. + span * t.liquid_butane_fraction as f32, y),
            pos2(split + 4. + span * t.vapor_butane_fraction as f32, y),
        ];
        for (k, tone) in [theme::PAPER, theme::GOOD, theme::ACCENT]
            .into_iter()
            .enumerate()
        {
            if let Some(prev) = previous {
                painter.line_segment([prev[k], points[k]], Stroke::new(1.5, tone));
            }
            painter.circle_filled(points[k], if i == index { 4. } else { 2.5 }, tone);
        }
        previous = Some(points);
        draw.record(ui, Button::Stage(i, Section::Profile), response);
    }
    ui.colored_label(theme::ACCENT, reading(&r.spec, &r.stages[index]));
}

fn summary(ui: &mut Ui, r: &ResultData) {
    let s = &r.spec;
    ui.colored_label(theme::ACCENT, "产品 · 摩尔分率");
    for (name, flow, x) in [
        ("馏出液", r.distillate_mol_s, r.distillate_butane_fraction),
        ("塔底液", r.bottoms_mol_s, r.bottoms_butane_fraction),
    ] {
        ui.label(format!(
            "{name}　{flow:.6} mol/s\n正丁烷 {x:.6}　正戊烷 {:.6}",
            1. - x
        ));
    }
    ui.colored_label(theme::ACCENT, "热负荷");
    ui.label(format!(
        "全凝器 {:.2} K　移出 {:.3} W\n再沸器　加入 {:.3} W",
        r.condenser_temperature_k, r.condenser_duty_w, r.reboiler_duty_w
    ));
    ui.colored_label(theme::ACCENT, "本次计算输入");
    ui.label(format!(
        "{} 块板 · 第 {} 板进料 · {} kPa\n{} mol/s · 正丁烷 {} · {} K\n回流比 {} · 馏出 / 进料 {}",
        s.trays,
        s.feed_tray,
        s.pressure_pa / 1000.,
        s.feed_mol_s,
        s.butane_fraction,
        s.feed_temperature_k,
        s.reflux_ratio,
        s.distillate_fraction
    ));
}

fn table(ui: &mut Ui, draw: &mut Drawing, r: &ResultData, index: usize) {
    let wide = ui.available_width() >= 780.;
    ui.label("从塔顶向下编号 · x、y 均为正丁烷摩尔分率");
    if wide {
        ui.columns(6, |cols| {
            let titles = [
                "级",
                "温度 K",
                "液相 x",
                "气相 y",
                "液流 mol/s",
                "汽流 mol/s",
            ];
            for (col, title) in cols.iter_mut().zip(titles) {
                col.colored_label(theme::MUTED, title);
            }
        });
    }
    for (i, t) in r.stages.iter().enumerate() {
        let selected = i == index;
        let response = if wide {
            let cells = [
                stage_name(&r.spec, t.number),
                format!("{:.2}", t.temperature_k),
                format!("{:.6}", t.liquid_butane_fraction),
                format!("{:.6}", t.vapor_butane_fraction),
                format!("{:.6}", t.liquid_mol_s),
                format!("{:.6}", t.vapor_mol_s),
            ];
            let row = ui.scope(|ui| {
                ui.columns(6, |cols| {
                    for (col, text) in cols.iter_mut().zip(cells) {
                        let color = if selected {
                            theme::ACCENT
                        } else {
                            theme::PAPER
                        };
                        col.add(
                            egui::Label::new(RichText::new(text).color(color)).selectable(false),
                        );
                    }
                });
            });
            row.response.interact(Sense::click())
        } else {
            ui.add(
                egui::Button::new(reading(&r.spec, t))
                    .wrap()
                    .selected(selected),
            )
        };
        draw.record(ui, Button::Stage(i, Section::Table), response);
    }
}
