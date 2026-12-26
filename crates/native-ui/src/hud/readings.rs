use super::View;
use crate::theme::{ACCENT, DANGER, GOOD, PAPER};
use egui::Color32;
use exa_native_client::{
    inventory::{Gather, Stack, Target},
    Frame,
};
use exa_protocol::{
    Cold, CraftResult, CraftStatus, GameMode, InventoryEntry, NeedsView, Shelter, UseEffect,
    TICKS_PER_SECOND,
};

/// Show published items independently of inventory access, including roaming and seat waits.
pub(super) fn stack<'a>(f: &Frame<'a>, slot: u8) -> Option<Stack<'a>> {
    let m = f.world;
    let entry = m.inventory.slots.get(usize::from(slot))?.as_ref()?;
    Some(Stack::from_entry(m, entry))
}

#[derive(Default)]
pub(super) struct Feedback {
    hp: Option<i32>,
    held: Option<(u8, Option<InventoryEntry>)>,
    needs: Option<(u64, String)>,
    craft: Option<CraftResult>,
    session_warning: String,
    warning_until: f64,
    pub hurt_until: f64,
    pub held_until: f64,
    needs_until: f64,
    craft_until: f64,
}

impl Feedback {
    pub fn update(&mut self, frame: &Frame<'_>, now: f64, in_panel: bool) {
        let m = frame.world;
        // The server can repeat the same text for many snapshots. Only announce
        // transitions seen in play, never the baseline after a session or focus change.
        if self.session_warning != m.container_error {
            self.session_warning.clone_from(&m.container_error);
            if self.hp.is_some() {
                self.warning_until = now + 3.;
            }
        }
        if in_panel || self.session_warning.is_empty() {
            self.warning_until = 0.;
        }
        if self.hp.replace(m.hp).is_some_and(|hp| hp > m.hp) {
            self.hurt_until = now + 1.8;
        }
        let selected = m.inventory.selected;
        let entry = m
            .inventory
            .slots
            .get(usize::from(selected))
            .and_then(Option::as_ref);
        if self
            .held
            .as_ref()
            .is_none_or(|(i, old)| *i != selected || old.as_ref() != entry)
        {
            self.held = Some((selected, entry.cloned()));
            self.held_until = now + 1.8;
        }
        if let Some(s) = &m.survival {
            let n = &s.needs;
            if self
                .needs
                .as_ref()
                .is_none_or(|(id, text)| *id != n.request_id || *text != n.feedback)
            {
                self.needs = Some((n.request_id, n.feedback.clone()));
                self.needs_until = now + 3.;
            }
        }
        let result = m.craft_view().and_then(|view| view.result.as_ref());
        if self.craft.as_ref() != result {
            self.craft = result.cloned();
            self.craft_until = now + 3.;
        }
    }

    pub fn message(&self, f: &Frame<'_>, now: f64) -> Option<(String, Color32)> {
        if let Some((_, text)) = self
            .needs
            .as_ref()
            .filter(|(_, t)| !t.is_empty() && now < self.needs_until)
        {
            return Some((text.clone(), PAPER));
        }
        if !self.session_warning.is_empty() && now < self.warning_until {
            return Some((self.session_warning.clone(), DANGER));
        }
        if let Some(job) = f.world.craft_view().and_then(|v| v.active.as_ref()) {
            let left = job.remaining_ticks as f32 / TICKS_PER_SECOND as f32;
            return Some((format!("制作中 · 剩余 {left:.1} 秒    Tab → C"), ACCENT));
        }
        self.craft
            .as_ref()
            .filter(|_| now < self.craft_until)
            .map(|r| {
                (
                    r.message.clone(),
                    if r.status == CraftStatus::Success {
                        GOOD
                    } else {
                        DANGER
                    },
                )
            })
    }
}

pub(super) fn heading(f: &Frame<'_>) -> String {
    if f.demo {
        return "离线漫游".into();
    }
    let m = f.world;
    let kind = if f.local_running {
        "单人"
    } else {
        "已连接"
    };
    let mut label = format!("{kind} · 玩家 {}", m.player_id);
    if let Some((mode, time)) = m.calendar {
        let (day, hour, minute) = time.calendar();
        label.push_str(match mode {
            GameMode::Sandbox => " · 沙盒",
            GameMode::Survival => " · 生存",
        });
        if let Some(s) = &m.survival {
            label.push_str(&format!(" 第 {} 代", s.life.generation));
        }
        label.push_str(&format!("    第 {day} 天 {hour:02}:{minute:02}"));
    }
    label
}

pub(super) fn alerts(hp: i32, needs: Option<&NeedsView>, hurt: bool) -> Vec<String> {
    let mut rows = Vec::new();
    let Some(n) = needs else {
        if hp <= 30 {
            rows.push("生命垂危".into());
        } else if hurt {
            rows.push("受伤".into());
        }
        return rows;
    };
    let t = n.thermal;
    let depletion = if n.water == 0 { "脱水" } else { "饥饿" };
    let mut food = (n.damage_in > 0).then(|| format!("{depletion} · {} 秒后扣血", n.damage_in));
    let mut cold = (t.damage_in > 0).then(|| format!("失温 · {} 秒后扣血", t.damage_in));
    if hp <= 2 {
        if cold.is_some() && (food.is_none() || t.damage_in < n.damage_in) {
            rows.extend(cold.take());
        } else {
            rows.extend(food.take());
        }
    }
    let bleeding = n.wounds.iter().any(|w| w.bleeding > 0);
    if bleeding {
        rows.push(match n.dressing {
            Some(d) => format!(
                "流血 · 包扎 {:.1} 秒",
                d.remaining as f32 / TICKS_PER_SECOND as f32
            ),
            None => "流血 · Tab → 身体".into(),
        });
    }
    if hp <= 30 {
        rows.push("生命垂危".into());
    }
    rows.extend(cold);
    rows.extend(food);
    if (1..=2000).contains(&n.water) {
        rows.push(format!("水分 {:.2}%", n.water as f32 / 100.));
    }
    if matches!(t.cold, Cold::Hypothermia | Cold::Severe) && t.damage_in == 0 {
        rows.push("失温 · 寻找庇护".into());
    }
    if !bleeding {
        if n.wounds.iter().any(|w| w.damage > 0) {
            rows.push("伤势 · Z 短休".into());
        } else if hurt {
            rows.push("受伤".into());
        }
    }
    if (2001..=6000).contains(&n.water) {
        rows.push("口渴".into());
    }
    if (1..=6000).contains(&n.food) {
        rows.push("饥饿".into());
    }
    if n.fatigue >= 6000 {
        rows.push("疲劳".into());
    }
    rows.truncate(2);
    rows
}

pub(super) fn thermal(n: &NeedsView) -> String {
    let t = n.thermal;
    let trend = match t.change.signum() {
        -1 => "↓",
        1 => "↑",
        _ => "·",
    };
    let cold = match t.cold {
        Cold::Normal => "",
        Cold::Chilly => "寒冷",
        Cold::Hypothermia => "失温",
        Cold::Severe => "严重失温",
    };
    let shelter = match t.shelter {
        Shelter::Surveying => "感知中",
        Shelter::Open => "露天",
        Shelter::Covered => "遮顶",
        Shelter::Enclosed => "庇护",
    };
    format!(
        "{:.2}°C {trend} {cold}  {shelter}",
        t.temperature as f32 / 100.
    )
}

pub(super) fn rest(hp: i32, n: &NeedsView) -> String {
    if let Some(r) = n.rest {
        let mut text = format!("短休 {} 秒   Z 结束", r.remaining_seconds);
        if r.healing_blocked {
            text.push_str(" · 暂停回血");
        } else if hp < 100 {
            text.push_str(&format!(" · {} 秒后回血", r.heal_in));
        }
        text
    } else {
        format!("疲劳 {:.1}%    Z 短休", n.fatigue as f32 / 100.)
    }
}

pub(super) fn interaction(frame: &Frame<'_>, view: &View<'_>) -> String {
    if frame.demo || !frame.connected {
        return String::new();
    }
    if let Some(hint) = &view.hint {
        return hint.text.into();
    }
    let m = frame.world;
    if m.online()
        .and_then(|o| o.scene())
        .and_then(|s| s.driven_by(m.player_id))
        .is_some()
    {
        return "驾驶中    W / S 前进或倒车    A / D 转向    V 停稳后下车".into();
    }
    let name = |block| {
        let id = m.item_registry.as_ref()?.block_item_id(block)?;
        Some(exa_native_client::item_name(m, id))
    };
    let open;
    let collect;
    let place;
    let remains;
    let forage;
    let consume;
    let mut parts = Vec::new();
    match view.target {
        Some(Target::Equipment { .. }) => parts.push("E 查看设备"),
        Some(Target::Container(pos)) => {
            open = format!("E 打开{}", name(m.terrain.get(pos)).unwrap_or("容器"));
            parts.push(&open);
        }
        None => {
            if let Some(item) = view.block.and_then(|b| b.collect).and_then(name) {
                collect = format!("左键采集{item}");
                parts.push(&collect);
            }
        }
    }
    let survival = m
        .survival
        .as_ref()
        .filter(|_| matches!(m.calendar, Some((GameMode::Survival, _))));
    if let Some(s) = survival {
        let n = &s.needs;
        if let Some(bag) = s.remains.iter().find(|bag| bag.reachable) {
            remains = format!("G 拾取遗物包 · {} 格", bag.stacks);
            parts.push(remains.as_str());
        }
        if let Some(held) = stack(frame, m.inventory.selected)
            .filter(|i| i.entry.quantity > 0 && i.entry.instance.is_none())
        {
            let action = match held.definition.and_then(|d| d.effect) {
                Some(UseEffect::Food(_)) if n.food < 10_000 => Some("进食"),
                Some(UseEffect::Water(_)) if n.water < 10_000 => Some("饮水"),
                _ => None,
            };
            if let Some(action) = action {
                consume = format!("U {action}（{}）", held.name);
                parts.push(&consume);
            }
        }
        match view.gather {
            Some(Gather::Drink) if n.water >= 10_000 => {}
            Some(Gather::Drink) if view.target.is_none() => parts.push("水面 · H 饮水"),
            Some(Gather::Drink) => parts.push("H 饮水"),
            Some(Gather::Berries) if n.forage_in == 0 => parts.push("H 采野果"),
            Some(Gather::Berries) => {
                forage = format!("采果还需 {} 秒", n.forage_in);
                parts.push(&forage);
            }
            None => {}
        }
    }
    if let Some(item) = view.block.and_then(|b| b.place).and_then(name) {
        place = format!("右键放置{item}（消耗 1）");
        parts.push(&place);
    }
    if survival.is_some_and(|s| s.needs.near_spawn && s.needs.claim_in == 0) {
        parts.push("K 领食水与绷带");
    }
    parts.join("    ")
}
