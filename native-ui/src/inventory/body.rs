use super::{Choice, Control, Pass};
use crate::theme::{ACCENT, BORDER, DANGER, GOOD, HOVER, MUTED, PAPER, SURFACE};
use egui::{vec2, Button, ProgressBar, RichText, Stroke, Ui};
use exa_protocol::{BodyPart, Cold, NeedsView, Shelter, Wound, DRESSING_TICKS};

fn name(part: BodyPart) -> &'static str {
    ["头部", "躯干", "左臂", "右臂", "左腿", "右腿"][part as usize]
}

pub(super) fn wound(part: BodyPart, w: Wound) -> String {
    let state = if w.bleeding > 0 {
        format!("流血 {} 级", w.bleeding)
    } else if w.bandaged {
        "已包扎".into()
    } else {
        "无流血".into()
    };
    let effect = match part {
        _ if w.damage == 0 => "功能正常",
        BodyPart::Head | BodyPart::Torso => "短休恢复减慢",
        BodyPart::LeftArm | BodyPart::RightArm => "近战间隔延长",
        BodyPart::LeftLeg | BodyPart::RightLeg => "步行与跳跃减弱",
    };
    format!(
        "{}    损伤 {} / 100\n{state}    ·    {effect}",
        name(part),
        w.damage
    )
}

pub(super) fn climate(n: &NeedsView) -> String {
    let t = n.thermal;
    let shelter = match t.shelter {
        Shelter::Surveying => "正在观察庇护",
        Shelter::Open => "露天",
        Shelter::Covered => "有遮挡",
        Shelter::Enclosed => "封闭庇护",
    };
    let cold = match t.cold {
        Cold::Normal => "体温正常",
        Cold::Chilly => "寒冷减慢回血",
        Cold::Hypothermia => "失温暂停回血",
        Cold::Severe => "严重失温，暂停回血",
    };
    let mut text = format!(
        "体温 {:.2}°C（{:+.2}°C/秒）    {cold}    ·    {shelter}",
        f32::from(t.temperature) / 100.,
        f32::from(t.change) / 100.
    );
    for (active, label) in [
        (t.snow, "雪冰"),
        (t.high, "高地"),
        (t.night, "夜间"),
        (t.active, "活动"),
    ] {
        if active {
            text.push_str("  ");
            text.push_str(label);
        }
    }
    text
}

impl Pass<'_> {
    pub(super) fn body(&mut self, ui: &mut Ui) {
        let Some(body) = self.items.as_ref().and_then(|i| i.body()) else {
            ui.colored_label(MUTED, "当前世界没有生存状态。");
            return;
        };
        let n = body.needs;
        ui.label(format!(
            "饱食 {:.1}%    水分 {:.1}%    疲劳 {:.1}%    近战间隔 {:.2} 秒",
            f32::from(n.food) / 100.,
            f32::from(n.water) / 100.,
            f32::from(n.fatigue) / 100.,
            f32::from(n.melee_ticks) / 30.
        ));
        ui.label(climate(n));
        for (cause, seconds) in [("饥渴", n.damage_in), ("失温", n.thermal.damage_in)] {
            if seconds > 0 {
                ui.colored_label(DANGER, format!("{cause}将在 {seconds} 秒后扣血"));
            }
        }
        for pair in BodyPart::ALL.as_chunks::<2>().0 {
            if ui.available_width() >= 486. {
                ui.columns(2, |cols| {
                    for (col, &part) in cols.iter_mut().zip(pair) {
                        self.part(col, part, n.wounds[part as usize], body.selected);
                    }
                });
            } else {
                for &part in pair {
                    self.part(ui, part, n.wounds[part as usize], body.selected);
                }
            }
        }
        ui.separator();
        let treatment = if let Some(d) = n.dressing {
            ui.label(format!(
                "正在包扎{}    还需 {:.1} 秒",
                name(d.part),
                f32::from(d.remaining) / 30.
            ));
            ui.add(
                ProgressBar::new(1. - f32::from(d.remaining) / f32::from(DRESSING_TICKS))
                    .fill(GOOD),
            );
            "取消包扎  Enter".into()
        } else {
            if let Some(slot) = body.first_bandage {
                ui.label(format!(
                    "绷带 ×{}    优先使用随身第 {} 格",
                    body.bandages,
                    slot + 1
                ));
            } else {
                ui.colored_label(ACCENT, "没有绷带，可在出生区领取补给。");
            }
            format!("包扎{}  Enter", name(body.selected))
        };
        if let Some(r) = n.rest {
            let healing = if r.healing_blocked {
                "暂停回血".into()
            } else {
                format!("{} 秒后恢复生命", r.heal_in)
            };
            ui.colored_label(
                GOOD,
                format!("短休剩余 {} 秒    {healing}", r.remaining_seconds),
            );
        }
        let items = self.items.as_ref().unwrap();
        let treat = items.treat().map(Choice::Submit);
        let rest = items.rest().map(Choice::Submit);
        let claim = items.claim().map(Choice::Submit);
        ui.horizontal_wrapped(|ui| {
            self.button(ui, &treatment, Control::Treat, treat, true);
            let label = if n.rest.is_some() {
                "结束短休"
            } else {
                "开始短休"
            };
            self.button(ui, label, Control::Rest, rest, false);
            self.button(ui, "领取应急补给", Control::Claim, claim, false);
        });
        if !n.near_spawn {
            ui.colored_label(MUTED, "应急补给仅限出生区。");
        }
        if n.claim_in > 0 {
            ui.colored_label(MUTED, format!("应急补给还需 {} 秒。", n.claim_in));
        }
        if n.forage_in > 0 {
            ui.colored_label(MUTED, format!("再次采集还需 {} 秒。", n.forage_in));
        }
        ui.colored_label(
            MUTED,
            "方向键选择流血部位，按 Enter 包扎或取消。保持静止 3 秒，成功消耗一件绷带。",
        );
        ui.colored_label(
            MUTED,
            "止血后短休恢复伤势。食水均需超过 60%，体温至少 35°C。",
        );
    }

    fn part(&mut self, ui: &mut Ui, part: BodyPart, w: Wound, selected: BodyPart) {
        let current = selected == part;
        let tint = if w.bleeding > 0 {
            DANGER
        } else if w.damage > 0 {
            ACCENT
        } else {
            PAPER
        };
        let label = RichText::new(wound(part, w)).color(tint);
        let button = Button::new(label)
            .fill(if current { HOVER } else { SURFACE })
            .stroke(if current {
                Stroke::new(2., ACCENT)
            } else {
                Stroke::new(1., BORDER)
            })
            .min_size(vec2(ui.available_width(), 66.))
            .wrap();
        let response = ui.add(button);
        if current {
            self.reveal(Control::Part(part), &response);
        }
        let action = self.items.as_ref().unwrap().select_part(part);
        self.track(Control::Part(part), &response, Some(Choice::Submit(action)));
    }
}
