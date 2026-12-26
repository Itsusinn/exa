use super::*;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(super) enum Task {
    Knife,
    Bar,
    Repair,
}

impl Task {
    fn id(self) -> &'static str {
        match self {
            Self::Knife => "exa:craft_stone_knife",
            Self::Bar => "exa:craft_crowbar",
            Self::Repair => "exa:repair_crowbar_small",
        }
    }
    fn tab(self) -> &'static str {
        if self == Self::Repair {
            "修理"
        } else {
            "制作"
        }
    }
    fn target(self) -> Option<u8> {
        (self == Self::Repair).then_some(4)
    }
    fn ticks(self, maker: bool) -> u16 {
        match self {
            Self::Knife if maker => 90,
            Self::Knife => 81,
            Self::Bar => 135,
            Self::Repair => 60,
        }
    }
}

pub(super) fn second(g: &Controller) -> Result<u64> {
    Ok(g.frame()
        .world
        .calendar
        .context("Missing world clock")?
        .1
        .elapsed_seconds())
}

fn row(g: &Controller, task: Task) -> Result<&exa_client_runtime::crafting::Recipe> {
    g.craft_catalog()
        .ok()
        .context("Missing catalog")?
        .iter()
        .find(|r| r.id == task.id())
        .context("Missing recipe")
}

pub(in super::super) fn pending(g: &Controller) -> Result<u64> {
    let v = g.craft_state();
    let id = v.pending_id.context("No new submission")?;
    ensure!(id > v.owner.context("No private state")?.request_id);
    Ok(id)
}

pub(in super::super) fn received(g: &Controller, id: u64, event: Event) -> bool {
    let v = g.craft_state();
    v.pending_id.is_none()
        && v.event == Some(event)
        && v.owner.is_some_and(|o| {
            o.request_id == id && o.result.as_ref().is_some_and(|r| r.request_id == id)
        })
}

impl Bench<'_> {
    pub(super) fn profession(&mut self, which: usize) -> Result<()> {
        self.open()?;
        let r = &mut self.r;
        r.choose("职业与技能", None)?;
        let v = r.c.game.craft_state();
        ensure!(v.skills.len() == 3 && v.skills.iter().all(|s| s.xp == 0 && s.select.is_some()));
        let name = ["木匠", "医护员", "机械师"][which];
        r.choose(&format!("{name}　+10"), Some(840.))?;
        ensure!(r.c.game.craft_state().pending_id.is_none());
        self.book.check(r)?;
        r.choose(&format!("确定选为{name}"), Some(840.))?;
        let id = pending(&r.c.game)?;
        r.wait("Profession receipt", |g| received(g, id, Event::Profession))?;
        self.book.job = name.to_owned();
        self.book.xp[which] = 10;
        self.book.check(r)?;
        ensure!(r
            .c
            .game
            .craft_state()
            .skills
            .iter()
            .all(|s| s.select.is_none()));
        ensure!(r.frame()?.has("职业已确认"), "Missing profession receipt");
        eprintln!("Confirmed profession option {which}, request {id}");
        self.close()
    }

    fn select(&mut self, task: Task, enabled: bool) -> Result<()> {
        self.open()?;
        self.r.choose(&format!("{}  ", task.tab()), None)?;
        let g = &self.r.c.game;
        let item = g.frame().world.item_label(if task == Task::Knife {
            "exa:craft/stone_knife"
        } else {
            "exa:crowbar"
        });
        let mut label = if task == Task::Repair {
            format!("小修 {item}  +8 耐久")
        } else {
            format!("{item} ×1（新工具）")
        };
        let recipe = row(g, task)?;
        ensure!(
            recipe.reason.is_none() == enabled
                && recipe.duration_ticks == task.ticks(self.maker())
                && recipe.experience == 2,
            "Unexpected {task:?} availability or cost"
        );
        if enabled {
            label.push_str("  ·  可准备");
        }
        self.r
            .choose(&label, Some(300.))
            .with_context(|| format!("Selecting {task:?}"))?;
        Ok(())
    }

    pub(super) fn prepare(&mut self, task: Task) -> Result<Action> {
        self.select(task, true)?;
        let r = &mut self.r;
        if task == Task::Repair {
            let recipe = row(&r.c.game, task)?;
            ensure!(
                recipe.targets.len() == 2
                    && recipe
                        .targets
                        .iter()
                        .zip([3, 4])
                        .all(|(t, slot)| t.item.slot == slot
                            && t.prepare.is_ok()
                            && t.item.entry.instance.is_some_and(|x| x.durability == 20))
            );
            let label = format!(
                "快捷栏 5　{} ×1",
                r.c.game.frame().world.item_label("exa:crowbar")
            );
            r.choose(&label, Some(840.))?;
        }
        r.choose(&format!("准备{}", task.tab()), Some(840.))?;
        let v = r.c.game.craft_state();
        let selected = v.selection.context("Preparation failed")?;
        ensure!(
            selected.recipe_id == task.id()
                && selected.target_slot == task.target()
                && v.pending_id.is_none()
        );
        let ticket = selected.start;
        ensure!(r.frame()?.has("尚未开工"), "Missing preparation notice");
        self.book.check(r)?;
        Ok(ticket)
    }

    pub(super) fn begin(&mut self, task: Task) -> Result<u64> {
        let ticks = task.ticks(self.maker());
        let r = &mut self.r;
        r.choose(&format!("开始{}", task.tab()), Some(840.))?;
        let id = pending(&r.c.game)?;
        r.wait("Action started", |g| received(g, id, Event::Started))?;
        let v = r.c.game.craft_state();
        let active = v
            .owner
            .and_then(|o| o.active.as_ref())
            .context("No action")?;
        ensure!(
            v.cancel.is_some()
                && active.recipe_id == task.id()
                && active.target_slot == task.target()
                && active.action_id == id
                && active.total_ticks == ticks
                && (1..=ticks).contains(&active.remaining_ticks)
        );
        eprintln!(
            "Started {task:?} request {id}, remaining {}/{ticks}",
            active.remaining_ticks
        );
        ensure!(r.frame()?.has(&format!("行动 #{id}　")), "Missing progress");
        self.book.check(r)?;
        Ok(id)
    }

    fn finish(&mut self, task: Task, id: u64) -> Result<()> {
        self.r
            .wait("Action completion", |g| received(g, id, Event::Completed))?;
        let v = self.r.c.game.craft_state();
        ensure!(v.cancel.is_none() && v.owner.unwrap().active.is_none());
        self.book.settle(task, &bag(self.r))?;
        self.book.check(self.r)?;
        eprintln!(
            "Completed {task:?} request {id} at revision {}",
            self.book.revision
        );
        Ok(())
    }

    pub(super) fn knife(&mut self) -> Result<()> {
        if self.book.won {
            self.prepare(Task::Knife)?;
            let id = self.begin(Task::Knife)?;
            self.finish(Task::Knife, id)?;
        } else {
            self.select(Task::Knife, false)?;
        }
        let recipe = row(&self.r.c.game, Task::Knife)?;
        ensure!(
            recipe.prepare.is_none()
                && recipe
                    .reason
                    .as_ref()
                    .is_some_and(|s| s.contains("材料不足")),
            "Missing stone should block preparation"
        );
        ensure!(
            self.r.frame()?.has("随身材料不足"),
            "Missing shortage notice"
        );
        self.close()
    }

    pub(super) fn parallel(&mut self) -> Result<()> {
        let task = if self.maker() {
            Task::Bar
        } else {
            Task::Repair
        };
        self.prepare(task)?;
        self.sync("prepared")?;
        let id = self.begin(task)?;
        let mut samples = vec![];
        let mut first = None;
        let deadline = Instant::now() + Duration::from_secs(3);
        loop {
            let g = &self.r.c.game;
            let v = g.craft_state();
            let a = v
                .owner
                .and_then(|o| o.active.as_ref())
                .context("Missing concurrent action")?;
            ensure!(
                a.action_id == id
                    && a.recipe_id == task.id()
                    && a.target_slot == task.target()
                    && a.total_ticks == task.ticks(self.maker())
                    && a.remaining_ticks > 0
            );
            let remaining = a.remaining_ticks;
            let first = *first.get_or_insert(remaining);
            ensure!(remaining <= first && Instant::now() < deadline);
            self.book.check(self.r)?;
            samples.push(json!({"second":second(g)?,"remaining":remaining,"ticks":a.total_ticks}));
            if samples.len() == 1 {
                self.sync("active")?;
            }
            if first - remaining >= 20 {
                break;
            }
            self.r.frame()?;
        }
        save("active", self.index, &Value::Array(samples))?;
        self.finish(task, id)?;
        self.sync("completed")?;
        self.record("settled")?;
        self.close()
    }
}
