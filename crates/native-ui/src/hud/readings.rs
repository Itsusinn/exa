use super::View;
use crate::theme::{ACCENT, DANGER, GOOD, PAPER};
use egui::Color32;
use exa_native_client::{
    controller::ActionNotice,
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
    job: Option<(u64, String)>,
    action_at: Option<std::time::Instant>,
    pending: bool,
    message: Option<(String, Color32)>,
    until: f64,
    pub hurt_until: f64,
    pub held_until: f64,
}

impl Feedback {
    pub fn update(&mut self, frame: &Frame<'_>, now: f64, in_panel: bool, view: &View<'_>) {
        let m = frame.world;
        let initialized = self.hp.is_some();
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
        if frame.demo || !frame.connected {
            self.message = None;
            return;
        }

        // One short-lived line. New evidence replaces older text instead of revealing it again
        // after a higher-priority message expires. A login or refocus establishes a baseline.
        let mut next = None;
        let action_at = view.action.map(|(at, _)| at);
        if self.action_at != action_at {
            self.action_at = action_at;
            self.message = None;
            if let Some((_, notice)) = view.action {
                next = Some(match notice {
                    ActionNotice::Waiting(text) => ((*text).into(), ACCENT),
                    ActionNotice::Problem(text) => ((*text).into(), DANGER),
                    ActionNotice::Inventory(text) => (text.clone(), GOOD),
                });
            }
        }
        if let Some(s) = &m.survival {
            let n = &s.needs;
            if self
                .needs
                .as_ref()
                .is_none_or(|(id, text)| *id != n.request_id || *text != n.feedback)
            {
                self.needs = Some((n.request_id, n.feedback.clone()));
                if initialized && !n.feedback.is_empty() {
                    next = Some((remedy(&n.feedback).into(), PAPER));
                }
            }
        }
        let craft = m.craft_view();
        let active = craft.and_then(|v| v.active.as_ref());
        if let Some(job) = active {
            if self.job.as_ref().is_none_or(|(id, _)| *id != job.action_id) {
                self.job = crate::crafting::job_label(frame, &job.recipe_id)
                    .map(|name| (job.action_id, name));
            }
        }
        let result = craft.and_then(|v| v.result.as_ref());
        if self.craft.as_ref() != result {
            self.craft = result.cloned();
            if let Some(r) = result.filter(|_| initialized) {
                match r.status {
                    CraftStatus::Success if active.is_some() => self.message = None,
                    CraftStatus::Success => {
                        let text = self
                            .job
                            .as_ref()
                            .filter(|(id, _)| *id == r.request_id)
                            .map_or_else(
                                || r.message.clone(),
                                |(_, label)| format!("已完成 · {label}"),
                            );
                        next = Some((text, GOOD));
                    }
                    CraftStatus::Interrupted | CraftStatus::Rejected => {
                        next = Some((crate::crafting::retry(r), DANGER));
                    }
                }
            }
        }
        if active.is_none() {
            self.job = None;
        }
        if self.session_warning != m.container_error {
            self.session_warning.clone_from(&m.container_error);
            if initialized && !in_panel && !m.container_error.is_empty() {
                next = Some((remedy(&m.container_error).into(), DANGER));
            }
        }
        if view.craft_pending && !self.pending {
            self.message = None;
        }
        self.pending = view.craft_pending;
        if in_panel {
            self.message = None;
        } else if next.is_some() {
            self.message = next;
            self.until = now + 3.;
        }
    }

    pub fn message(&self, f: &Frame<'_>, now: f64) -> Option<(String, Color32)> {
        if f.demo || !f.connected {
            return None;
        }
        if let Some(message) = self.message.as_ref().filter(|_| now < self.until) {
            return Some(message.clone());
        }
        if self.pending {
            return Some(("制作请求已提交，等待确认…".into(), ACCENT));
        }
        let job = f.world.craft_view()?.active.as_ref()?;
        let left = job.remaining_ticks as f32 / TICKS_PER_SECOND as f32;
        Some((format!("制作中 · 剩余 {left:.1} 秒    Tab → C"), ACCENT))
    }
}

fn remedy(text: &str) -> &str {
    match text {
        "目标太远或被遮挡。" | "目标已变化、被遮挡或过远。" => {
            "目标太远或被遮挡 · 靠近后重新瞄准"
        }
        "当前快捷栏为空。" => "快捷栏为空 · 按 1–9 选择方块",
        "当前物品不是可放置方块。" => "当前物品无法放置 · 按 1–9 选择方块",
        "物品已变化。" => "物品已变化 · 重新选中食物或饮用水",
        "放置位置被占用或超出世界边界。" => "位置被占用或越界 · 换一个空位",
        "不能在玩家或角色身体内放置方块。" => "角色挡住了位置 · 退后或换个空位",
        "请先取空容器再破坏。" => "容器非空 · 按 E 打开，取空后再拆",
        "物品栏已满，无法收取方块。" | "背包空间不足。" => {
            "背包空间不足 · 按 Tab 整理后重试"
        }
        "物品栏已满，物品留在地面。" => "背包已满 · 按 Tab 整理后再按 G",
        "请先拾取放置位置的物品。" => "地面有物品 · 靠近按 G 拾取后再放置",
        _ => text,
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

pub(super) fn interaction(frame: &Frame<'_>, view: &View<'_>) -> String {
    if frame.demo || !frame.connected {
        return String::new();
    }
    if let Some(hint) = &view.hint {
        return hint.text.into();
    }
    let m = frame.world;
    if crate::vitals::driving(frame) {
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
