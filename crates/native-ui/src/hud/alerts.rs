use super::{Capture, Panel, Pass};
use crate::{
    theme::{ACCENT, DANGER},
    vitals,
};
use egui::Color32;
use exa_protocol::{Cold, GameMode, NeedsView, UseEffect, BANDAGE, TICKS_PER_SECOND};

pub(super) struct Alert {
    pub text: String,
    pub color: Color32,
}

impl Pass<'_, '_> {
    pub(super) fn needs(&self) -> Option<&NeedsView> {
        let m = self.frame.world;
        if self.frame.demo || !matches!(m.calendar, Some((GameMode::Survival, _))) {
            return None;
        }
        Some(&m.survival.as_ref()?.needs)
    }

    fn controlling(&self) -> bool {
        self.view.panel == Panel::None
            && self.view.capture == Capture::Captured
            && !self.frame.seat_pending
            && !self.hud.journal.open
    }

    fn bleeding(&self, n: &NeedsView) -> String {
        if let Some(d) = n.dressing {
            return format!(
                "流血 · 包扎 {:.1} 秒",
                d.remaining as f32 / TICKS_PER_SECOND as f32
            );
        }
        let step = if n.rest.is_some() {
            "先结束短休"
        } else if let Some(reason) = vitals::care_blocker(self.frame) {
            reason
        } else if !self
            .frame
            .world
            .inventory
            .iter()
            .any(|s| s.item_id == BANDAGE && s.quantity > 0)
        {
            if n.near_spawn && n.claim_in == 0 {
                "身体页领补给"
            } else {
                "寻找绷带"
            }
        } else if self.hud.journal.open {
            "返回背包按 B"
        } else {
            match self.view.panel {
                Panel::Body => "选伤处按 Enter 包扎",
                Panel::Inventory => "B 身体 → 包扎",
                Panel::Craft => "C 返回背包 → B",
                Panel::None => "Tab → 身体 B",
                _ => "到身体页包扎",
            }
        };
        format!("流血 · {step}")
    }

    fn rest_step(&self) -> &'static str {
        if let Some(step) = vitals::care_blocker(self.frame) {
            step
        } else if self.controlling() {
            "站稳按 Z 短休"
        } else {
            "身体页短休"
        }
    }

    pub(super) fn rest(&self, n: &NeedsView) -> String {
        let value = vitals::percent(n.fatigue);
        if let Some(r) = n.rest {
            let mut text = format!("短休 {} 秒", r.remaining_seconds);
            if self.controlling() {
                text.push_str("   Z 结束");
            }
            if r.healing_blocked {
                text.push_str(" · 暂停回血");
            } else if self.frame.world.hp < 100 && r.heal_in < r.remaining_seconds {
                text.push_str(&format!(" · {} 秒后回血", r.heal_in));
            } else {
                text.push_str(&format!(" · 疲劳 {value}"));
            }
            return text;
        }
        if n.fatigue >= 5500 {
            let interval = f32::from(n.melee_ticks) / TICKS_PER_SECOND as f32;
            return format!("疲劳 {value}    近战间隔 {interval:.2} 秒");
        }
        let hint = if self.controlling()
            && vitals::care_blocker(self.frame).is_none()
            && !n.wounds.iter().any(|w| w.bleeding > 0)
        {
            "Z 短休"
        } else {
            ""
        };
        format!("疲劳 {value}    {hint}")
    }

    fn supply_step(&self, n: &NeedsView, water: bool) -> &'static str {
        let m = self.frame.world;
        let available = |s: &exa_protocol::InventoryEntry| {
            let effect = m.item_registry.as_ref()?.get(&s.item_id)?.effect?;
            (s.quantity > 0
                && s.instance.is_none()
                && matches!(effect, UseEffect::Water(_)) == water)
                .then_some(())
        };
        if n.dressing.is_some() {
            return "包扎后补充";
        }
        if self.controlling()
            && m.inventory
                .slots
                .get(m.inventory.selected as usize)
                .and_then(Option::as_ref)
                .and_then(available)
                .is_some()
        {
            return if water { "U 饮水" } else { "U 进食" };
        }
        if m.inventory.iter().any(|s| available(s).is_some()) {
            return if water {
                "背包饮水"
            } else {
                "背包进食"
            };
        }
        if self.controlling() && !vitals::driving(self.frame) {
            if water {
                return "瞄准水面按 H";
            }
            if n.near_spawn && n.claim_in == 0 {
                return "K 领补给";
            }
            if n.forage_in == 0 {
                return "对草地按 H 采果";
            }
        }
        if water {
            "寻找水源"
        } else {
            "寻找食物"
        }
    }

    pub(super) fn alerts(&self) -> Vec<Alert> {
        let hp = self.frame.world.hp;
        let hurt = self.now < self.hud.feedback.hurt_until;
        let mut rows = Vec::with_capacity(2);
        let mut push = |text, color| {
            if rows.len() < 2 {
                rows.push(Alert { text, color });
            }
        };
        let Some(n) = self.needs() else {
            if hp <= 30 {
                push("生命垂危".into(), DANGER);
            } else if hurt {
                push("受伤".into(), DANGER);
            }
            return rows;
        };
        let t = n.thermal;
        let mut food = (n.damage_in > 0).then(|| {
            let (depletion, step) = match (n.water, n.food) {
                (0, 0) => ("脱水且饥饿", "补水并进食"),
                (0, _) => ("脱水", "快饮水"),
                _ => ("饥饿", "快进食"),
            };
            format!("{depletion} · {} 秒后扣血 · {step}", n.damage_in)
        });
        let mut cold = (t.damage_in > 0).then(|| {
            let step = if t.shelter == exa_protocol::Shelter::Enclosed {
                "留在庇护处"
            } else {
                "找庇护"
            };
            format!("失温 · {} 秒后扣血 · {step}", t.damage_in)
        });
        // Both timers deal two HP. Preserve the shared food/water timer on a tie.
        if hp <= 2 {
            let first = if cold.is_some() && (food.is_none() || t.damage_in < n.damage_in) {
                cold.take()
            } else {
                food.take()
            };
            if let Some(text) = first {
                push(text, DANGER);
            }
        }
        let bleeding = n.wounds.iter().any(|w| w.bleeding > 0);
        if bleeding {
            push(self.bleeding(n), DANGER);
        }
        if hp <= 30 {
            push("生命垂危".into(), DANGER);
        }
        for text in cold.into_iter().chain(food) {
            push(text, DANGER);
        }

        let injured = n.wounds.iter().any(|w| w.damage > 0);
        let lowest = n.water.min(n.food);
        let supply = || {
            let water = n.water <= n.food;
            let state = if water { "水分" } else { "饱食" };
            let action = self.supply_step(n, water);
            let (stage, color) = vitals::supply(lowest);
            (format!("{state}{stage} · {action}"), color)
        };
        if (1..=2000).contains(&lowest) {
            let (text, color) = supply();
            push(text, color);
        }
        if matches!(t.cold, Cold::Hypothermia | Cold::Severe) && t.damage_in == 0 {
            push(format!("失温 · {}", vitals::warmth(t)), DANGER);
        }
        if (2001..=6000).contains(&lowest)
            || (6001..=6500).contains(&lowest) && (injured || hp < 100)
        {
            let (text, color) = supply();
            push(text, color);
        }
        let can_treat = injured && n.rest.is_none() && vitals::healing(n).is_none();
        if can_treat {
            push(format!("伤势 · {}", self.rest_step()), ACCENT);
        } else if !bleeding && !injured && hurt {
            push("受伤".into(), DANGER);
        }
        if t.cold == Cold::Chilly || t.cold == Cold::Normal && t.change < 0 {
            let state = if t.cold == Cold::Chilly {
                "寒冷"
            } else {
                "体温下降"
            };
            push(format!("{state} · {}", vitals::warmth(t)), ACCENT);
        }
        if n.fatigue >= 5500 && n.rest.is_none() && !bleeding && !can_treat {
            let (stage, color) = vitals::fatigue(n.fatigue);
            push(format!("{stage} · {}", self.rest_step()), color);
        }
        rows
    }
}
