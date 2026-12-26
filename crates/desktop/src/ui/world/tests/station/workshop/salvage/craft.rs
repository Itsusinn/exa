use super::*;
use bench::jobs::{pending, received};
use exa_client_runtime::crafting::Event;

#[derive(Clone, Copy, Debug, PartialEq)]
enum Job {
    Bed,
    Box,
    Bandage,
    Repair,
}

impl Job {
    fn spec(self) -> (&'static str, &'static str, Option<u8>, u16) {
        match self {
            Self::Bed => ("拆解", "exa:dismantle_bed", Some(5), 90),
            Self::Box => ("拆解", "exa:dismantle_toolbox", Some(5), 90),
            Self::Bandage => ("制作", "exa:craft_bandage", None, 60),
            Self::Repair => ("修理", "exa:repair_crowbar_standard", Some(4), 108),
        }
    }

    fn select(self, r: &mut Run, b: &Book) -> Result<()> {
        let (tab, id, _, ticks) = self.spec();
        r.choose(&format!("{tab}  "), None)?;
        let w = r.c.game.frame().world;
        let mut label = match self {
            Self::Bed | Self::Box => {
                format!("拆解 {} ×1", w.item_label(b.slots[5][1].as_str().unwrap()))
            }
            Self::Bandage => format!(
                "{} ×1  ·  {}",
                w.item_label("exa:bandage"),
                w.item_label("exa:craft/cloth")
            ),
            Self::Repair => format!("常修 {}  +24 耐久", w.item_label(BAR)),
        };
        let row =
            r.c.game
                .craft_catalog()
                .ok()
                .and_then(|rows| rows.iter().find(|x| x.id == id))
                .context("Missing recipe")?;
        let locked = self == Self::Repair && b.job.is_empty();
        ensure!(row.experience == 2 && row.duration_ticks == if locked { 120 } else { ticks });
        if self == Self::Repair {
            ensure!(
                row.current_level == u8::from(!locked)
                    && row.required_level == 1
                    && row.targets.len() == 2
            );
            for (t, slot) in row.targets.iter().zip([0, 4]) {
                let tool = t.item.entry.instance.context("Missing repair target")?;
                ensure!(
                    usize::from(t.item.slot) == slot
                        && t.item.entry.item_id == BAR
                        && t.item.entry.quantity == 1
                        && t.item.durability_max == Some(60)
                        && b.slots[slot][4] == tool.durability
                        && b.slots[slot][3] == format!("{:032x}", u128::from_be_bytes(tool.uuid))
                );
                // Material preflight precedes the durability check once all scrap has been spent.
                let spent = b.slots[4][4] == 59;
                ensure!(
                    row.materials.len() == 1
                        && row.materials[0].item_id == "exa:craft/scrap"
                        && row.materials[0].required == 2
                        && row.materials[0].have == if spent { 0 } else { 2 }
                );
                if slot == 0 || locked || spent {
                    let reason = if spent {
                        "随身材料不足"
                    } else if slot == 0 {
                        "耐久上限"
                    } else {
                        "技能等级不足"
                    };
                    ensure!(
                        t.prepare.as_ref().is_err_and(|s| s.contains(reason)),
                        "Wrong repair exclusion at slot {slot}"
                    );
                } else {
                    ensure!(tool.durability == 35 && t.prepare.is_ok());
                }
            }
        }
        if row.reason.is_none() {
            label.push_str("  ·  可准备");
        }
        r.choose(&label, Some(300.))
            .with_context(|| format!("Selecting {self:?}"))?;
        Ok(())
    }

    fn settle(self, b: &mut Book) {
        let s = b.slots.as_array_mut().unwrap();
        match self {
            Self::Bed | Self::Box => {
                let bed = self == Self::Bed;
                s[3][4] = json!(38);
                s[5] = json!([5, "exa:plank", if bed { 6 } else { 2 }, "", 0]);
                s.insert(
                    6,
                    json!([
                        6,
                        if bed {
                            "exa:craft/cloth"
                        } else {
                            "exa:craft/scrap"
                        },
                        2,
                        "",
                        0
                    ]),
                );
                b.xp[if bed { 0 } else { 2 }] = 2;
            }
            Self::Bandage => {
                s.remove(6);
                s[4][4] = json!(23);
                s[6][2] = json!(3);
                b.xp[1] = 2;
            }
            Self::Repair => {
                s.remove(6);
                s[3][4] = json!(36);
                s[4][4] = json!(59);
                b.xp[2] = 14;
            }
        }
        b.revision += 1;
    }

    fn costs(self, r: &mut Run, b: &Book) -> Result<()> {
        let (slot, wear, max) = if self == Self::Bandage {
            (4, 1, 24)
        } else {
            (3, 2, 40)
        };
        let item = &b.slots[slot];
        let w = r.c.game.frame().world;
        let name = w.item_label(item[1].as_str().unwrap());
        let mut lines = vec![format!("所需工具　{name}　磨损 {wear} 点耐久")];
        match self {
            Self::Bed | Self::Box => {
                let (n, id) = if self == Self::Bed {
                    (6, "exa:craft/cloth")
                } else {
                    (2, "exa:craft/scrap")
                };
                lines.push(format!("回收　{} ×{n}", w.item_label("exa:plank")));
                lines.push(format!("回收　{} ×2", w.item_label(id)));
            }
            Self::Bandage => {
                lines.push(format!("产物　{} ×1", w.item_label("exa:bandage")));
                lines.push(format!("{}　2 / 2", w.item_label("exa:craft/cloth")));
            }
            Self::Repair => lines.push(format!("{}　2 / 2", w.item_label("exa:craft/scrap"))),
        }
        let l = r.frame()?;
        ensure!(lines.iter().all(|s| l.has(s)), "Missing {self:?} costs");
        peek(r, item, max)
    }

    fn perform(self, r: &mut Run, b: &mut Book, cancel: bool) -> Result<()> {
        self.select(r, b)?;
        let (tab, id, slot, ticks) = self.spec();
        self.costs(r, b)?;
        if let Some(slot) = slot {
            let name =
                r.c.game
                    .frame()
                    .world
                    .item_label(b.slots[slot as usize][1].as_str().unwrap());
            let target = format!("快捷栏 {}　{name} ×1", slot + 1);
            r.choose(&target, Some(840.))?;
        }
        r.choose(&format!("准备{tab}"), Some(840.))?;
        let v = r.c.game.craft_state();
        ensure!(
            v.pending_id.is_none()
                && v.selection
                    .is_some_and(|s| s.recipe_id == id && s.target_slot == slot),
            "Wrong {self:?} preparation"
        );
        let l = r.frame()?;
        ensure!(l.has("尚未开工"), "Missing local preparation notice");
        if let Some(index) = slot {
            ensure!(
                l.has(&format!("已选　快捷栏 {}", index + 1)),
                "Missing selected slot"
            );
        }
        if self == Self::Repair {
            ensure!(l.has("35/60　#00c62200"), "Missing bound repair ID");
        }
        b.check(r)?;
        r.choose(&format!("开始{tab}"), Some(840.))?;
        let request = pending(&r.c.game)?;
        r.wait("Salvage started", |g| received(g, request, Event::Started))?;
        let v = r.c.game.craft_state();
        let a = v
            .owner
            .and_then(|o| o.active.as_ref())
            .context("Missing active action")?;
        ensure!(
            v.cancel.is_some()
                && a.recipe_id == id
                && a.target_slot == slot
                && a.total_ticks == ticks
                && (1..=ticks).contains(&a.remaining_ticks)
                && a.action_id == request
        );
        ensure!(
            r.frame()?.has(&format!("行动 #{request}　")),
            "Missing progress"
        );
        b.check(r)?;
        if cancel {
            r.choose("取消行动", Some(840.))?;
            let stop = pending(&r.c.game)?;
            ensure!(stop > request);
            r.wait("Salvage interrupted", |g| {
                received(g, stop, Event::Interrupted)
            })?;
            ensure!(r.frame()?.has("取消"), "Missing cancellation");
        } else {
            r.wait("Salvage completion", |g| {
                received(g, request, Event::Completed)
            })?;
            self.settle(b);
        }
        let v = r.c.game.craft_state();
        ensure!(v.cancel.is_none() && v.owner.unwrap().active.is_none());
        b.check(r)?;
        eprintln!(
            "{self:?} request={request} ticks={ticks} cancelled={cancel} revision={}",
            b.revision
        );
        Ok(())
    }
}

fn peek(r: &mut Run, item: &Value, max: u32) -> Result<()> {
    let id = item[3].as_str().context("Missing tool key")?;
    let slot = item[0].as_u64().unwrap() + 1;
    let name = r.c.game.frame().world.item_label(item[1].as_str().unwrap());
    let label = format!(
        "快捷栏 {slot}　{name} ×1　耐久 {}/{max}　#{}",
        item[4],
        &id[24..]
    );
    let point = r
        .frame()?
        .hit(&label)
        .with_context(|| format!("Missing tool in hotbar slot {slot}"))?;
    r.point(point);
    let until = Instant::now() + Duration::from_secs(2);
    loop {
        let l = r.frame()?;
        ensure!(l.hit(&label) == Some(point), "Tool moved during hover");
        if l.has(id) {
            return Ok(());
        }
        ensure!(
            Instant::now() < until,
            "Missing full tool ID at hotbar slot {slot}"
        );
    }
}

fn train(r: &mut Run, b: &mut Book) -> Result<()> {
    Job::Repair.select(r, b)?;
    let l = r.frame()?;
    ensure!(
        l.has("技能等级不足") && l.has("耐久上限"),
        "Missing disabled target reasons"
    );
    peek(r, &b.slots[0], 60)?;
    peek(r, &b.slots[4], 60)?;
    ensure!(r
        .c
        .game
        .craft_state()
        .skills
        .iter()
        .all(|s| s.select.is_some()));
    r.choose("职业与技能", None)?;
    r.choose("机械师　+10", Some(840.))?;
    ensure!(
        r.c.game.craft_state().pending_id.is_none() && r.frame()?.has("经验 +10"),
        "Missing profession confirmation"
    );
    r.choose("确定选为机械师", Some(840.))?;
    let id = pending(&r.c.game)?;
    r.wait("Mechanic", |g| received(g, id, Event::Profession))?;
    b.xp[2] = 12;
    b.job = "机械师".into();
    b.check(r)
}

pub(super) fn work(r: &mut Run, b: &mut Book, role: usize, reopened: bool) -> Result<()> {
    r.tap(Key::Tab)?;
    r.tap(Key::C)?;
    ensure!(
        r.c.ui.world.ui.panel == Panel::Craft && r.frame()?.has("随身制作"),
        "Missing craft page"
    );
    if !reopened {
        let job = if role == 1 { Job::Bed } else { Job::Box };
        job.perform(r, b, false)?;
        r.tap(Key::C)?;
        ensure!(r.c.ui.world.ui.panel == Panel::Inventory);
        r.tap(Key::C)?;
        if role == 1 {
            Job::Bandage.perform(r, b, false)?;
        } else {
            train(r, b)?;
            for cancel in [true, false] {
                Job::Repair.perform(r, b, cancel)?;
            }
        }
    }
    if role == 2 {
        Job::Repair.select(r, b)?;
        peek(r, &b.slots[0], 60)?;
        peek(r, &b.slots[4], 60)?;
    }
    r.choose("职业与技能", None)?;
    let v = r.c.game.craft_state();
    ensure!(v.skills.len() == 3 && v.skills.iter().all(|s| s.select.is_some() == (role == 1)));
    let title = if role == 1 {
        "未选择职业"
    } else {
        "机械师"
    };
    ensure!(
        r.frame()?.has(&format!("第 1 代　·　{title}")),
        "Wrong role display"
    );
    r.tap(Key::C)?;
    ensure!(
        r.c.ui.world.ui.panel == Panel::Inventory && r.frame()?.has("随身物品"),
        "Missing inventory"
    );
    r.tap(Key::Tab)?;
    Ok(())
}
