use super::{Choice, Control, Pass};
use crate::theme::{ACCENT, BORDER, DANGER, GOOD, HOVER, MUTED, PAPER, SURFACE};
use crate::vitals;
use egui::{vec2, Button, ProgressBar, RichText, Stroke, Ui};
use exa_protocol::{BodyPart, Cold, NeedsView, Shelter, Wound, DRESSING_TICKS, TICKS_PER_SECOND};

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
        Cold::Hypothermia => "失温暂停回血，近战变慢",
        Cold::Severe => "严重失温，暂停回血，近战变慢",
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
    if t.cold != Cold::Normal || t.change < 0 {
        text.push_str("    ·    ");
        text.push_str(vitals::warmth(t));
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
        ui.horizontal_wrapped(|ui| {
            for (label, value) in [("饱食", n.food), ("水分", n.water)] {
                let (state, tint) = vitals::supply(value);
                ui.colored_label(tint, format!("{label} {} {state}", vitals::percent(value)));
            }
            let (state, tint) = vitals::fatigue(n.fatigue);
            ui.colored_label(tint, format!("疲劳 {} {state}", vitals::percent(n.fatigue)));
            ui.label(format!(
                "近战间隔 {:.2} 秒",
                f32::from(n.melee_ticks) / TICKS_PER_SECOND as f32
            ));
        });
        let items = self.items.as_ref().unwrap();
        let can_claim = !items.provision_pending()
            && n.near_spawn
            && n.claim_in == 0
            && !vitals::driving(&self.frame);
        let urgent = n.dressing.is_some() || n.wounds.iter().any(|w| w.bleeding > 0);
        if !urgent {
            self.supplies(ui, n);
        }
        ui.label(climate(n));
        if let Some(reason) = vitals::care_blocker(&self.frame) {
            ui.colored_label(ACCENT, format!("包扎或短休前，请{reason}。"));
        } else if let Some(steps) = vitals::healing(n) {
            ui.colored_label(ACCENT, format!("短休可减疲劳。恢复生命和伤势还需{steps}。"));
        } else if n.rest.is_none()
            && (self.frame.world.hp < 100 || n.wounds.iter().any(|w| w.damage > 0))
        {
            ui.colored_label(GOOD, "恢复条件已满足，站稳后点「开始短休」恢复生命和伤势。");
        }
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
            ui.horizontal_wrapped(|ui| {
                ui.label(format!(
                    "正在包扎{}    还需 {:.1} 秒",
                    name(d.part),
                    f32::from(d.remaining) / TICKS_PER_SECOND as f32
                ));
                ui.add(
                    ProgressBar::new(1. - f32::from(d.remaining) / f32::from(DRESSING_TICKS))
                        .desired_width(110.)
                        .desired_height(8.)
                        .fill(GOOD),
                );
            });
            "取消包扎  Enter".into()
        } else {
            if let Some(slot) = body.first_bandage {
                ui.label(format!(
                    "绷带 ×{}    优先使用随身第 {} 格",
                    body.bandages,
                    slot + 1
                ));
            } else {
                let source = if can_claim {
                    "没有绷带，点「领取应急补给」。"
                } else {
                    "没有绷带，可用石刀和布料制作，或寻找诊所药箱。"
                };
                ui.colored_label(ACCENT, source);
            }
            format!("包扎{}  Enter", name(body.selected))
        };
        if let Some(r) = n.rest {
            let healing = if r.healing_blocked {
                "暂停回血".into()
            } else if r.heal_in >= r.remaining_seconds {
                "短休即将结束".into()
            } else if self.frame.world.hp < 100 {
                format!("{} 秒后恢复生命", r.heal_in)
            } else if n.wounds.iter().any(|w| w.damage > 0) {
                format!("{} 秒后恢复伤势", r.heal_in)
            } else {
                "生命已满".into()
            };
            ui.colored_label(
                GOOD,
                format!(
                    "短休剩余 {}    {healing}",
                    vitals::duration(r.remaining_seconds)
                ),
            );
        }
        let items = self.items.as_ref().unwrap();
        let treat = items.treat().map(Choice::Submit);
        let rest = items.rest().map(Choice::Submit);
        let claim = items.claim().filter(|_| can_claim).map(Choice::Submit);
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
        if urgent {
            self.supplies(ui, n);
        }
        ui.colored_label(
            MUTED,
            "方向键选择流血部位，按 Enter 包扎或取消。保持静止 3 秒，成功消耗一件绷带。",
        );
        ui.colored_label(
            MUTED,
            "止血后短休恢复伤势。食水均需超过 60%，体温至少 35°C。疲劳达 60% 和 90% 时近战变慢。",
        );
    }

    fn supplies(&self, ui: &mut Ui, n: &NeedsView) {
        let items = self.items.as_ref().unwrap();
        if let Some(held) = items.stack(super::Slot::Player(items.selected())) {
            if let Some(p) = held.portion(n) {
                ui.label(format!("快捷栏 {} · {}", held.name, vitals::preview(p)));
            }
        }
        if n.forage_in > 0 || n.claim_in > 0 || !n.near_spawn {
            ui.horizontal_wrapped(|ui| {
                if n.forage_in > 0 {
                    ui.colored_label(MUTED, vitals::forage(n.forage_in));
                }
                if n.claim_in > 0 {
                    ui.colored_label(
                        MUTED,
                        self.bindings.hint(&format!(
                            "出生区 K 应急补给还需 {}",
                            vitals::duration(n.claim_in)
                        )),
                    );
                } else if !n.near_spawn {
                    ui.colored_label(MUTED, self.bindings.hint("K 应急补给仅限出生区。"));
                }
            });
        }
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
