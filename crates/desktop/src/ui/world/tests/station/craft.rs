use super::{driver::Run, plan::*};
use anyhow::{ensure, Context, Result};
use exa_client_runtime::{
    crafting::Event,
    input::{Key, Panel},
    Controller,
};
use std::collections::BTreeMap;

pub(super) struct Ledger {
    totals: BTreeMap<&'static str, i32>,
    hammer: Option<[u8; 16]>,
    durability: u32,
}

impl Ledger {
    pub fn new() -> Self {
        Self {
            totals: RAW.into(),
            hammer: None,
            durability: 40,
        }
    }

    pub fn change(&mut self, item: &'static str, amount: i32) -> Result<()> {
        let n = self.totals.get(item).copied().unwrap_or_default() + amount;
        ensure!(n >= 0, "Insufficient material deduction for {item}");
        if n == 0 {
            self.totals.remove(item);
        } else {
            self.totals.insert(item, n);
        }
        Ok(())
    }

    pub fn audit(&mut self, game: &Controller, rev: u64, jobs: u8) -> Result<()> {
        let w = game.frame().world;
        let survival = w.survival.as_ref().context("Missing survival state")?;
        ensure!(survival.life.generation == 1 && survival.needs.claim_in == 0);
        ensure!(w.hp == 100 && !w.dead() && !w.flying && w.container_error.is_empty());
        ensure!(w.inventory.revision == rev && w.inventory.slots.len() == 36);
        let mut actual = BTreeMap::new();
        for (i, slot) in w.inventory.slots.iter().enumerate() {
            let Some(item) = slot else { continue };
            ensure!(item.quantity > 0);
            *actual.entry(item.item_id.as_str()).or_insert(0) += i32::try_from(item.quantity)?;
            if item.item_id == HAMMER {
                let tool = item.instance.context("Missing stone hammer instance")?;
                ensure!(i == 1 && tool.uuid != [0; 16] && item.quantity == 1);
                ensure!(*self.hammer.get_or_insert(tool.uuid) == tool.uuid);
                ensure!(tool.durability == self.durability);
                let registry = w.item_registry.as_ref().context("Missing item catalog")?;
                ensure!(registry.get(HAMMER).and_then(|d| d.durability_max) == Some(40));
            } else {
                ensure!(item.instance.is_none());
            }
        }
        ensure!(
            actual == self.totals,
            "Inventory mismatch at revision {rev}"
        );
        let v = game.craft_state();
        let owner = v.owner.context("Missing personal crafting state")?;
        ensure!(owner.progression.profession().is_none());
        ensure!(v.pending_id.is_none() && owner.active.is_none());
        let xp: Vec<_> = v.skills.iter().map(|s| s.xp).collect();
        ensure!(xp == [jobs.min(3) * 2, 0, jobs.saturating_sub(3) * 2]);
        eprintln!(
            "Inventory revision {rev}, skill experience {xp:?}, stone hammer {:?}",
            self.hammer.map(|_| self.durability)
        );
        Ok(())
    }

    pub fn final_stock(&self, game: &Controller) -> Result<()> {
        let slots = &game.frame().world.inventory.slots;
        ensure!(self.hammer.is_some() && self.durability == 13);
        ensure!(self.totals == [(HAMMER, 1), (PIPE, 7), (CABLE, 17), (WOOD, 1), (COAL, 1)].into());
        ensure!(slots[9].as_ref().is_some_and(|s| s.item_id == WOOD));
        ensure!(slots[14].as_ref().is_some_and(|s| s.item_id == COAL));
        Ok(())
    }
}

impl Run {
    pub fn craft(&mut self, book: &mut Ledger) -> Result<()> {
        book.audit(&self.c.game, 0, 0)?;
        let w = self.c.game.frame().world;
        ensure!(w.terrain.equipment.is_empty());
        for (i, (id, qty)) in RAW.into_iter().enumerate() {
            let slot = w.inventory.slots[i + 9]
                .as_ref()
                .context("Missing starting materials")?;
            ensure!(slot.item_id == id && slot.quantity == qty as u32);
        }
        self.tap(Key::Tab)?;
        ensure!(self.c.ui.world.ui.panel == Panel::Inventory);
        self.tap(Key::C)?;
        ensure!(self.c.ui.world.ui.panel == Panel::Craft);
        for (i, job) in JOBS.into_iter().enumerate() {
            self.job(job)
                .with_context(|| format!("Craft job {}: {}", i + 1, job.0))?;
            for &(item, amount) in job.3 {
                book.change(item, amount)?;
            }
            book.durability -= job.2;
            book.audit(&self.c.game, i as u64 + 1, i as u8 + 1)?;
        }
        for (slot, id) in self.c.game.frame().world.inventory.slots.iter().zip(BAR) {
            ensure!(slot.as_ref().is_some_and(|s| s.item_id == id));
        }
        self.tap(Key::Tab)?;
        ensure!(self.c.ui.world.ui.panel == Panel::None);
        self.capture()
    }

    pub(super) fn job(&mut self, job: Job) -> Result<()> {
        let target = (job.0 == "dismantle_toolbox").then_some((13, BOX, 1));
        self.run_job(job, target, false)
    }

    pub(super) fn run_job(
        &mut self,
        (name, ticks, wear, changes): Job,
        source: Option<(u8, &str, u32)>,
        hud: bool,
    ) -> Result<()> {
        let id = format!("exa:{name}");
        let target = source.map(|s| s.0);
        let tab = if target.is_some() { "拆解" } else { "制作" };
        self.choose(&format!("{tab}  "), None)?;
        let g = &self.c.game;
        let row = g
            .craft_catalog()
            .ok()
            .context("Missing recipe catalog")?
            .iter()
            .find(|r| r.id == id)
            .context("Missing recipe")?;
        ensure!(row.reason.is_none() && row.duration_ticks == ticks && row.experience == 2);
        if wear == 0 {
            ensure!(row.tools.is_empty());
        } else {
            ensure!(
                row.tools.len() == 1 && row.tools[0].item_id == HAMMER && row.tools[0].wear == wear
            );
        }
        let w = g.frame().world;
        let before = w.inventory.clone();
        let owner = g.craft_state().owner.context("Missing crafting state")?;
        let previous = owner.request_id;
        let skills = owner.progression.clone();
        let (item, n) = changes[0];
        let label = w.item_label(item);
        let mut candidate = None;
        let title = if let Some((slot, kind, count)) = source {
            ensure!(row.targets.len() == 1);
            let t = &row.targets[0];
            ensure!(
                t.prepare.is_ok()
                    && t.item.slot == slot
                    && t.item.entry.item_id == kind
                    && t.item.entry.quantity == count
            );
            let location = if slot < 9 {
                format!("快捷栏 {}", slot + 1)
            } else {
                format!("背包 {}", slot - 8)
            };
            let name = w.item_label(kind);
            candidate = Some(format!("{location}　{name} ×{count}"));
            format!("拆解 {name} ×1")
        } else if matches!(item, HAMMER | "exa:craft/stone_knife") {
            format!("{label} ×1（新工具）")
        } else if let [m] = row.materials.as_slice() {
            format!("{label} ×{n}  ·  {}", w.item_label(&m.item_id))
        } else {
            format!("{label} ×{n}")
        };
        self.choose(&format!("{title}  ·  可准备"), Some(300.))?;
        if let Some(label) = &candidate {
            self.choose(label, Some(840.))?;
        }
        self.choose(&format!("准备{tab}"), Some(840.))?;
        let view = self.c.game.craft_state();
        let selected = view.selection.context("No prepared selection")?;
        ensure!(
            selected.recipe_id == id && selected.target_slot == target && view.pending_id.is_none()
        );
        let frame = self.frame()?;
        ensure!(frame.has("尚未开工"), "Missing preparation confirmation");
        if let Some(label) = &candidate {
            ensure!(
                frame.has(&format!("已选　{label}　·　本次只拆 1 件")),
                "Missing one-unit confirmation"
            );
        }
        self.choose(&format!("开始{tab}"), Some(840.))?;
        let request = self
            .c
            .game
            .craft_state()
            .pending_id
            .context("Craft not submitted")?;
        ensure!(request > previous);
        self.wait("Craft start", |g| {
            let v = g.craft_state();
            v.event == Some(Event::Started)
                && v.pending_id.is_none()
                && v.owner
                    .and_then(|o| o.active.as_ref())
                    .is_some_and(|a| a.remaining_ticks < ticks)
        })?;
        let owner = self
            .c
            .game
            .craft_state()
            .owner
            .context("Missing craft start receipt")?;
        let active = owner.active.as_ref().context("Missing action")?;
        ensure!(owner
            .result
            .as_ref()
            .is_some_and(|r| r.request_id == request));
        ensure!(owner.request_id == request && active.action_id == request);
        ensure!(active.recipe_id == id && active.target_slot == target);
        ensure!(active.total_ticks == ticks && active.remaining_ticks > 0);
        ensure!(self.c.game.frame().world.inventory == before && owner.progression == skills);
        ensure!(
            self.frame()?.has(&format!("行动 #{request}　")),
            "Missing action progress"
        );
        self.wait("Craft countdown", |g| {
            g.craft_state()
                .owner
                .and_then(|o| o.active.as_ref())
                .is_some_and(|a| {
                    a.action_id == request && a.remaining_ticks > 0 && a.remaining_ticks + 6 < ticks
                })
        })?;
        if hud {
            self.tap(Key::Tab)?;
            ensure!(
                self.c.ui.world.ui.panel == Panel::None && self.frame()?.has("制作中 · 剩余"),
                "Missing HUD craft progress"
            );
        }
        self.wait("Craft completion", |g| {
            let v = g.craft_state();
            v.event == Some(Event::Completed)
                && v.owner
                    .and_then(|o| o.result.as_ref())
                    .is_some_and(|r| r.request_id == request)
                && g.frame().world.inventory.revision == before.revision + 1
        })?;
        eprintln!("{id} completed in {ticks} steps, hammer wear {wear}");
        Ok(())
    }
}

#[test]
fn materials_wear_and_spares_balance() -> Result<()> {
    let mut book = Ledger::new();
    ensure!(book.totals.len() == 6 && book.totals[WOOD] == 4 && book.totals[BOX] == 1);
    ensure!(book.change(SCRAP, -1).is_err());
    ensure!(book.change(IRON, -13).is_err() && book.totals[IRON] == 12);
    for (_, _, wear, delta) in JOBS {
        for &(item, amount) in delta {
            book.change(item, amount)?;
        }
        book.durability -= wear;
    }
    ensure!(book.durability == 13 && !book.totals.contains_key(BOX));
    ensure!(book.totals[TANK] == 2 && book.totals[CABLE] == 24 && book.totals[PIPE] == 8);
    for (_, _, slot, _, _) in PLAN {
        book.change(BAR[slot], -1)?;
    }
    ensure!(book.change(TANK, -1).is_err());
    ensure!(book.totals == [(HAMMER, 1), (PIPE, 7), (CABLE, 17), (WOOD, 1), (COAL, 1)].into());
    Ok(())
}
