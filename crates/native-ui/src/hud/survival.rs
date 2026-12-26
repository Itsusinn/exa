//! The clock and carried supplies belong to the live character, never the learned preference.
use super::Pass;
use exa_protocol::{Cold, NeedsView, Shelter, UseEffect, WorldClock, BANDAGE, TICKS_PER_SECOND};

#[derive(Default)]
pub(super) struct Daylight {
    last: Option<WorldClock>,
    period: Period,
}

#[derive(Default, PartialEq, Eq)]
enum Period {
    #[default]
    Day,
    Evening,
    Night,
    Dawn,
}

impl Daylight {
    pub fn observe(&mut self, clock: WorldClock) {
        // Published world frames include fractional ticks. Allow one second for coalesced
        // frames, never bridge a rewind, a long gap, or the initial login baseline.
        let continuous = self.last.replace(clock).is_some_and(|previous| {
            matches!(
                clock.elapsed_ticks().checked_sub(previous.elapsed_ticks()),
                Some(0..=TICKS_PER_SECOND)
            )
        });
        self.period = match clock.calendar().1 {
            19..=23 | 0..=5 => Period::Night,
            17..=18 => Period::Evening,
            6 if continuous && matches!(self.period, Period::Night | Period::Dawn) => Period::Dawn,
            _ => Period::Day,
        };
    }

    pub fn phase(&self) -> &'static str {
        match self.period {
            Period::Evening => "傍晚找庇护",
            Period::Night => "夜间保暖",
            Period::Dawn => "天亮了",
            Period::Day => "白天补给",
        }
    }

    pub fn seek_shelter(&self, n: &NeedsView) -> bool {
        n.thermal.shelter != Shelter::Enclosed
            && (matches!(self.period, Period::Evening | Period::Night)
                || n.thermal.cold != Cold::Normal
                || n.thermal.change < 0)
    }
}

#[derive(Default)]
struct Pack {
    food: u32,
    water: u32,
    bandages: u32,
    knife: bool,
    cloth: u32,
}

impl Pass<'_, '_> {
    fn pack(&self) -> Pack {
        let world = self.frame.world;
        let mut pack = Pack::default();
        for item in world.inventory.iter().filter(|s| s.quantity > 0) {
            if let Some(tool) = item.instance {
                pack.knife |= item.item_id == "exa:craft/stone_knife" && tool.durability > 0;
                continue;
            }
            let effect = world
                .item_registry
                .as_ref()
                .and_then(|r| r.get(&item.item_id))
                .and_then(|def| def.effect);
            match effect {
                Some(UseEffect::Food(_)) => pack.food += item.quantity,
                Some(UseEffect::Water(_)) => pack.water += item.quantity,
                None if item.item_id == BANDAGE => pack.bandages += item.quantity,
                None if item.item_id == "exa:craft/cloth" => pack.cloth += item.quantity,
                _ => {}
            }
        }
        pack
    }

    pub(super) fn survival_plan(&self, n: &NeedsView) -> (String, &'static str) {
        let period = &self.hud.goals.daylight.period;
        let t = n.thermal;
        let cold = t.cold != Cold::Normal || t.change < 0;
        if matches!(period, Period::Night | Period::Evening) || cold {
            let label = match period {
                Period::Night => "夜间 19:00–06:00",
                Period::Evening => "傍晚 · 19 时入夜",
                Period::Dawn => "天亮了 · 先保暖",
                Period::Day => "白天保暖",
            };
            let (status, action) = match t.shelter {
                Shelter::Surveying => ("感知中", "等庇护状态更新"),
                Shelter::Open => ("露天", "找或搭屋顶和三面墙"),
                Shelter::Covered => ("仅遮顶", "方块搭顶，头高处围三面墙"),
                Shelter::Enclosed if n.rest.is_some() => ("庇护", "短休不跳夜，留意敌人"),
                Shelter::Enclosed if n.food <= 6000 || n.water <= 6000 => {
                    ("庇护", "留在庇护处，先补食水")
                }
                Shelter::Enclosed if cold => ("庇护", "留此回暖，安全时 Z 短休"),
                Shelter::Enclosed if *period == Period::Evening => ("庇护", "入夜前检查食水与退路"),
                Shelter::Enclosed => ("庇护", "确认安全，站稳按 Z 短休"),
            };
            return (format!("{label} · {status}"), action);
        }
        if *period == Period::Dawn {
            return ("天亮了 · 寻找道路与村庄".into(), "留足返程水，规划供水");
        }
        let p = self.pack();
        let counts = format!("食物 {}  饮用水 {}  绷带 {}", p.food, p.water, p.bandages);
        let action = if p.food > 0 && p.water > 0 && p.bandages > 0 {
            match t.shelter {
                Shelter::Enclosed => "已有庇护，留足备用食水",
                Shelter::Covered => "仅遮顶，需方块屋顶和三面墙",
                _ => "天黑前找屋顶和三面墙",
            }
        } else if self.view.provision_pending {
            "等待补给确认"
        } else if n.near_spawn && n.claim_in == 0 {
            "出生区按 K 领食水和绷带"
        } else if p.food == 0 && n.forage_in == 0 {
            "瞄准草地或树叶按 H 采果"
        } else if p.water == 0 && n.claim_in == 0 {
            "回出生区按 K 领饮用水"
        } else if p.water == 0 {
            "搜箱找饮用水，H 只直饮"
        } else if p.food == 0 {
            "搜箱找口粮或等采果冷却"
        } else if p.knife && p.cloth >= 2 {
            "Tab → C 用石刀和布料制绷带"
        } else if p.knife {
            "凑齐两份布料，用石刀制绷带"
        } else if n.claim_in > 0 {
            "搜箱找绷带或等补给冷却"
        } else {
            "搜箱找绷带或回出生区补给"
        };
        (counts, action)
    }
}
