use super::Navigation;
use crate::theme::{self, display, Role, ACCENT, MUTED};
use egui::{vec2, DragValue, Key, RichText, Slider, Ui};
use exa_native_client::settings::{Antialiasing, Particles, Preset, Settings, Shadow, UiScale};
use std::ops::RangeInclusive;

impl Navigation {
    pub fn preferences(&mut self, ui: &mut Ui, settings: &mut Settings, v7: bool) {
        section(ui, "显示");
        self.choice(
            ui,
            "界面缩放",
            &mut settings.scale,
            &[
                (UiScale::Auto, "自动"),
                (UiScale::Percent100, "100%"),
                (UiScale::Percent110, "110%"),
                (UiScale::Percent125, "125%"),
            ],
        );
        self.toggle(ui, "全屏显示", &mut settings.fullscreen);
        let mut preset = settings.preset();
        self.choice(
            ui,
            "画质",
            &mut preset,
            &[
                (Preset::Low, "低"),
                (Preset::Medium, "中"),
                (Preset::High, "高（默认）"),
                (Preset::Ultra, "极高"),
                (Preset::Custom, "自定义"),
            ],
        );
        if preset != settings.preset() {
            settings.select(preset);
        }
        let mut quality = settings.quality();
        self.choice(
            ui,
            "阴影",
            &mut quality.shadow,
            &[
                (Shadow::Low, "低 · 48 米"),
                (Shadow::Medium, "中 · 72 米"),
                (Shadow::High, "高 · 100 米"),
                (Shadow::Ultra, "极高 · 144 米"),
            ],
        );
        if v7 {
            self.choice(
                ui,
                "雨雪粒子",
                &mut quality.particles,
                &[
                    (Particles::Sparse, "稀疏 · 25%"),
                    (Particles::Medium, "适中 · 50%"),
                    (Particles::Full, "完整 · 100%"),
                ],
            );
        }
        self.toggle(ui, "全局光照", &mut quality.gi);
        self.choice(
            ui,
            "抗锯齿",
            &mut quality.antialiasing,
            &[
                (Antialiasing::Off, "关闭"),
                (Antialiasing::Fxaa, "FXAA"),
                (Antialiasing::Msaa2, "MSAA 2×"),
                (Antialiasing::Msaa4, "MSAA 4×"),
                (Antialiasing::Taa, "TAA"),
            ],
        );
        let hint = match quality.antialiasing {
            Antialiasing::Off => "保留原始像素边缘。",
            Antialiasing::Fxaa => "开销较低，画面稍柔和。",
            Antialiasing::Msaa2 => "平滑轮廓，保留纹理清晰度。",
            Antialiasing::Msaa4 => "更细致地平滑轮廓，显卡开销较高。",
            Antialiasing::Taa => "改善细节闪烁，移动时可能出现拖影。",
        };
        ui.label(RichText::new(hint).size(14.).color(MUTED));
        if quality != settings.quality() {
            settings.customize(quality);
        }

        section(ui, "操作");
        if let Some(value) = self.number(ui, "视野范围", settings.fov(), 55.0..=100.0, 1., "°")
        {
            let _ = settings.set_fov(value);
        }
        if let Some(value) = self.number(
            ui,
            "鼠标灵敏度",
            settings.sensitivity(),
            0.5..=2.0,
            0.05,
            "×",
        ) {
            let _ = settings.set_sensitivity(value);
        }
        section(ui, "界面反馈");
        self.toggle(ui, "界面动效与受伤提示", &mut settings.motion);
        self.toggle(ui, "界面音效", &mut settings.ui_sound);
        if v7 {
            section(ui, "声音");
            if let Some(value) = self.number(
                ui,
                "世界音量",
                settings.world_volume(),
                0.0..=100.0,
                1.,
                "%",
            ) {
                let _ = settings.set_world_volume(value);
            }
            self.toggle(ui, "世界静音", &mut settings.world_muted);
        }
        ui.add_space(8.);
    }

    fn toggle(&mut self, ui: &mut Ui, label: &'static str, value: &mut bool) {
        self.choice(ui, label, value, &[(false, "关闭"), (true, "开启")]);
    }

    fn choice<T: PartialEq + Copy>(
        &mut self,
        ui: &mut Ui,
        label: &'static str,
        value: &mut T,
        choices: &[(T, &str)],
    ) {
        let index = choices.iter().position(|(v, _)| v == value).unwrap_or(0);
        let response = theme::button(ui, label, Role::Normal, Some(choices[index].1));
        self.record(label, &response, false);
        if ui.ctx().current_pass_index() != 0 {
            return;
        }
        let key = |key| response.has_focus() && ui.input(|i| i.key_pressed(key));
        let count = choices.len();
        if response.clicked() || key(Key::ArrowRight) {
            *value = choices[(index + 1) % count].0;
        } else if response.secondary_clicked() || key(Key::ArrowLeft) {
            *value = choices[(index + count - 1) % count].0;
        }
    }

    fn number(
        &mut self,
        ui: &mut Ui,
        label: &'static str,
        mut value: f64,
        range: RangeInclusive<f64>,
        step: f64,
        unit: &'static str,
    ) -> Option<f64> {
        let caption = ui.label(label);
        ui.horizontal(|ui| {
            ui.spacing_mut().slider_width = (ui.available_width() - 92.).max(32.);
            let slider = ui
                .add(
                    Slider::new(&mut value, range.clone())
                        .step_by(step)
                        .show_value(false)
                        .trailing_fill(true),
                )
                .labelled_by(caption.id);
            self.record(label, &slider, false);
            let number = ui
                .add(
                    DragValue::new(&mut value)
                        .range(range)
                        .speed(step)
                        .min_size(vec2(78., 32.))
                        .fixed_decimals(if step < 1. { 2 } else { 0 })
                        .suffix(unit)
                        .update_while_editing(false),
                )
                .labelled_by(caption.id);
            self.record(label, &number, true);
            (slider.changed() || number.changed()).then_some(value)
        })
        .inner
    }
}

fn section(ui: &mut Ui, title: &str) {
    ui.add_space(8.);
    ui.label(RichText::new(title).font(display(20.)).color(ACCENT));
}
