//! Read-only presentation shared by the live HUD and body page.
use crate::theme::{ACCENT, DANGER, PAPER};
use egui::Color32;
use exa_client_runtime::{inventory::Portion, Frame};
use exa_protocol::{Cold, NeedsView, Shelter, ThermalView, UseEffect};
use std::borrow::Cow;

pub(crate) fn duration(seconds: u16) -> String {
    match (seconds / 60, seconds % 60) {
        (0, s) => format!("{s} 秒"),
        (m, 0) => format!("{m} 分钟"),
        (m, s) => format!("{m} 分 {s} 秒"),
    }
}

pub(crate) fn forage(seconds: u16) -> String {
    format!("个人采果还需 {}", duration(seconds))
}

// The server reports max(personal, patch) at the time of the attempt.
// The receipt has no location or live deadline. Never carry it into target selection.
pub(crate) fn receipt(text: &str) -> Cow<'_, str> {
    if let Some(wait) = text
        .strip_prefix("此处还需等待 ")
        .and_then(|s| s.split_once(" 秒才能"))
        .filter(|(_, action)| *action == "采果。" || action.starts_with("采集"))
        .and_then(|(seconds, _)| seconds.parse::<u16>().ok())
    {
        return format!("上次采集点 · 当时需等 {}（含个人冷却）", duration(wait)).into();
    }
    if let Some(wait) = text
        .strip_prefix("还需 ")
        .and_then(|s| s.strip_suffix(" 秒才能领取。"))
        .and_then(|s| s.parse::<u16>().ok())
    {
        return format!("出生区 K 补给 · 申请时还需 {}", duration(wait)).into();
    }
    text.into()
}

pub(crate) const NEAR_FULL: u16 = 9500;

pub(crate) fn recommend(p: Portion) -> bool {
    // Keep the last five percent quiet. Outside the healing warning range,
    // suggest a whole portion only when none of it would be wasted.
    p.gain > 0 && p.level <= NEAR_FULL && (p.overflow == 0 || p.level <= 6500)
}

pub(crate) fn preview(p: Portion) -> String {
    let stat = match p.effect {
        UseEffect::Food(_) => "饱食",
        UseEffect::Water(_) => "水分",
    };
    if p.gain == 0 {
        return format!("{stat}已满 · 不消耗");
    }
    format!("{stat} {}", gain(p))
}

pub(crate) fn gain(p: Portion) -> String {
    let mut label = format!("+{}", percent(p.gain));
    if p.overflow > 0 {
        label.push_str(&format!(" · 溢出 {}", percent(p.overflow)));
    }
    label
}

pub(crate) fn driving(frame: &Frame<'_>) -> bool {
    let m = frame.world;
    m.online()
        .and_then(|o| o.scene())
        .and_then(|s| s.driven_by(m.player_id))
        .is_some()
}

pub(crate) fn care_blocker(frame: &Frame<'_>) -> Option<&'static str> {
    if frame.seat_pending {
        Some("等待座位确认")
    } else if driving(frame) {
        Some("先停稳下车")
    } else if frame.world.craft_view().is_some_and(|c| c.active.is_some()) {
        Some("先结束制作")
    } else {
        None
    }
}

pub(crate) fn percent(value: u16) -> String {
    // Preserve the strict healing boundary and distinguish the last unit from zero.
    format!("{}.{:02}%", value / 100, value % 100)
}

// The five-point margins are advisory. Only 60% and 90% change melee speed.
pub(crate) fn fatigue(value: u16) -> (&'static str, Color32) {
    match value {
        9000.. => ("极度疲劳", DANGER),
        8500.. => ("近战将更慢", ACCENT),
        6000.. => ("近战变慢", ACCENT),
        5500.. => ("近战将变慢", ACCENT),
        _ => ("", PAPER),
    }
}

pub(crate) fn supply(value: u16) -> (&'static str, Color32) {
    match value {
        0 => ("耗尽", DANGER),
        1..=2000 => ("告急", DANGER),
        2001..=6000 => ("不足", ACCENT),
        6001..=6500 => ("偏低", ACCENT),
        _ => ("", PAPER),
    }
}

pub(crate) fn warmth(t: ThermalView) -> &'static str {
    if t.shelter == Shelter::Enclosed {
        "留在庇护处回暖"
    } else {
        "找屋顶和三面墙"
    }
}

pub(crate) fn injury(n: &NeedsView) -> String {
    let cuts = n.wounds.iter().filter(|w| w.bleeding > 0).count();
    let worst = n.wounds.iter().map(|w| w.bleeding).max().unwrap_or(0);
    if cuts > 0 {
        return format!("{cuts} 处流血 · 最高 {worst} 级");
    }
    let wounds = n.wounds.iter().filter(|w| w.damage > 0).count();
    if wounds > 0 {
        let damage = n.wounds.iter().map(|w| w.damage).max().unwrap_or(0);
        return format!("{wounds} 处伤 · 最重 {damage}/100");
    }
    String::new()
}

pub(crate) fn healing(n: &NeedsView) -> Option<String> {
    let mut steps = Vec::new();
    if n.wounds.iter().any(|w| w.bleeding > 0) {
        steps.push("全部止血");
    }
    match (n.food <= 6000, n.water <= 6000) {
        (true, true) => steps.push("食水均补至超过 60%"),
        (true, false) => steps.push("饱食补至超过 60%"),
        (false, true) => steps.push("水分补至超过 60%"),
        _ => {}
    }
    if matches!(n.thermal.cold, Cold::Hypothermia | Cold::Severe) {
        steps.push("回暖至 35°C");
    }
    (!steps.is_empty()).then(|| steps.join("、"))
}
