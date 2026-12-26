use super::View;
use crate::theme::{ACCENT, DANGER, GOOD, PAPER};
use crate::vitals;
use egui::Color32;
use exa_client_runtime::{
    controller::ActionNotice,
    inventory::{Gather, Stack, Target},
    Frame,
};
use exa_protocol::{
    Cold, CraftResult, CraftStatus, GameMode, NeedsView, Shelter, UseEffect, TICKS_PER_SECOND,
};

/// Show published items independently of inventory access during seat waits.
pub(super) fn stack<'a>(f: &Frame<'a>, slot: u8) -> Option<Stack<'a>> {
    let m = f.world;
    let entry = m.inventory.slots.get(usize::from(slot))?.as_ref()?;
    Some(Stack::from_entry(m, entry))
}

#[derive(Default)]
pub(super) struct Feedback {
    hp: Option<i32>,
    held: Option<(u8, Option<String>)>,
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
        let item = entry.map(|s| s.item_id.as_str());
        // Stack changes already have a count and a receipt. Only announce a new selection.
        if self
            .held
            .as_ref()
            .is_none_or(|(i, old)| *i != selected || old.as_deref() != item)
        {
            self.held = Some((selected, item.map(str::to_owned)));
            self.held_until = if initialized { now + 1.8 } else { 0. };
        }
        if in_panel {
            self.held_until = 0.;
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
        let survival = matches!(m.calendar, Some((GameMode::Survival, _)));
        if let Some(s) = m.survival.as_ref().filter(|_| survival) {
            let n = &s.needs;
            if self
                .needs
                .as_ref()
                .is_none_or(|(id, text)| *id != n.request_id || *text != n.feedback)
            {
                self.needs = Some((n.request_id, n.feedback.clone()));
                if initialized && !n.feedback.is_empty() && !matches!(next, Some((_, DANGER))) {
                    next = Some((
                        view.settings
                            .bindings
                            .hint(&vitals::receipt(remedy(&n.feedback))),
                        PAPER,
                    ));
                }
            }
        }
        let craft = m.craft_view().filter(|_| survival);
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
                    CraftStatus::Success if matches!(next, Some((_, DANGER))) => {}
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

    pub fn message(&self, now: f64) -> Option<(&str, Color32, f64)> {
        let (text, tint) = self.message.as_ref().filter(|_| now < self.until)?;
        Some((text, *tint, self.until))
    }

    pub fn progress(&self, f: &Frame<'_>) -> Option<String> {
        if self.pending {
            return Some("制作请求已提交，等待确认…".into());
        }
        let job = f.world.craft_view()?.active.as_ref()?;
        let left = job.remaining_ticks as f32 / TICKS_PER_SECOND as f32;
        Some(format!("制作中 · 剩余 {left:.1} 秒    Tab → C"))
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
        "不能在玩家或角色身体内放置方块。" => "角色挡住了位置 · 跳起垫脚或换个空位",
        "请先取空容器再破坏。" => "容器非空 · 按 E 打开，取空后再拆",
        "物品栏已满，无法收取方块。" | "背包空间不足。" => {
            "背包空间不足 · 按 Tab 整理后重试"
        }
        "物品栏已满，物品留在地面。" => "背包已满 · 按 Tab 整理后再按 G",
        "请先拾取放置位置的物品。" => "地面有物品 · 靠近按 G 拾取后再放置",
        _ => text,
    }
}

pub(super) fn heading(
    f: &Frame<'_>,
    weather: Option<exa_client_runtime::weather::Weather>,
) -> String {
    let Some((mode, time)) = f.world.calendar else {
        return "同步时间中…".into();
    };
    let (day, hour, minute) = time.calendar();
    let mut label = format!("第 {day} 天  {hour:02}:{minute:02}");
    if let Some(w) = weather {
        label.push_str(if w.snow > 0. {
            "  雪"
        } else if w.rain > 0. {
            "  雨"
        } else if w.cloud >= 0.5 {
            "  多云"
        } else {
            "  晴"
        });
    }
    if mode == GameMode::Sandbox {
        label.push_str("  ·  沙盒");
    }
    label
}

pub(super) fn percent(value: u16) -> String {
    if (1..100).contains(&value) {
        "<1%".into()
    } else {
        format!("{}%", value / 100)
    }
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
    format!("{}°C {trend} {cold}  {shelter}", t.temperature / 100)
}

pub(super) fn interaction(frame: &Frame<'_>, view: &View<'_>) -> String {
    if frame.demo || !frame.connected {
        return String::new();
    }
    if let Some(actor) = view.actor {
        return match actor {
            super::ActorHint::Zombie { .. } => "F 近战".into(),
            super::ActorHint::Obscured => String::new(),
        };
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
        Some(exa_client_runtime::item_name(m, id))
    };
    let target = match view.target {
        Some(Target::Equipment { .. }) => Some("E 查看设备".to_owned()),
        Some(Target::Container(pos)) if view.block.is_some_and(|b| b.cell == pos) => {
            view.block.and_then(|b| b.harvest).map(|_| "E 打开".into())
        }
        Some(Target::Container(pos)) => Some(format!(
            "E 打开{}",
            name(m.terrain.get(pos)).unwrap_or("容器")
        )),
        None => None,
    };
    let collect = view.block.and_then(|b| {
        (b.harvest == Some(exa_client_runtime::industry::Harvest::Available))
            .then(|| "左键采集".to_owned())
    });
    let place = view.block.and_then(|b| b.place).and_then(|p| {
        use exa_client_runtime::industry::Blocked;
        let item = name(p.block)?;
        let Some(reason) = p.blocked else {
            return Some(format!("右键放置{item}（消耗 1）"));
        };
        let cause = match reason {
            Blocked::SelfCollision => "自己挡住",
            Blocked::Actor => "角色或车辆挡住",
            Blocked::Drop => "先按 G 拾取",
            Blocked::Occupied => "位置被占用",
        };
        Some(format!("{item} ×1 暂不可放 · {cause}"))
    });
    let survival = m
        .survival
        .as_ref()
        .filter(|_| matches!(m.calendar, Some((GameMode::Survival, _))));
    let remains = survival
        .and_then(|s| s.remains.iter().find(|bag| bag.reachable))
        .map(|bag| format!("G 拾取遗物包 · {} 格", bag.stacks));
    let supplies = survival.filter(|_| !view.provision_pending);
    let gather = supplies.and_then(|s| {
        let n = &s.needs;
        match view.gather? {
            Gather::Drink if n.water > vitals::NEAR_FULL => None,
            Gather::Drink if target.is_none() => Some("水面 · H 饮水".into()),
            Gather::Drink => Some("H 饮水".into()),
            Gather::Berries if n.forage_in == 0 => Some("H 采野果".into()),
            Gather::Berries => Some(vitals::forage(n.forage_in)),
        }
    });
    let consume = supplies.and_then(|s| {
        let held = stack(frame, m.inventory.selected)?;
        let p = held.portion(&s.needs)?;
        let verb = match p.effect {
            UseEffect::Food(_) => "进食",
            UseEffect::Water(_) if view.gather == Some(Gather::Drink) => return None,
            UseEffect::Water(_) => "饮水",
        };
        vitals::recommend(p).then(|| format!("U {verb}（{}）{}", held.name, vitals::gain(p)))
    });
    // Keep the cost next to the target, even on a surface that also offers gathering.
    // Personal shortcuts yield to the two most relevant actions at the point of aim.
    let cooldown =
        survival.is_some_and(|s| s.needs.forage_in > 0) && view.gather == Some(Gather::Berries);
    let surface = if cooldown {
        [collect, gather]
    } else {
        [gather, collect]
    };
    let mut actions = [target, remains]
        .into_iter()
        .chain(surface)
        .chain([consume])
        .flatten();
    let first = actions.next();
    let second = place.or_else(|| actions.next());
    first
        .into_iter()
        .chain(second)
        .collect::<Vec<_>>()
        .join("    ")
}
