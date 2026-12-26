//! Natural spawn to a shelf, a recovered chest and two crafted hand tools.
mod jobs;
mod storage;

use super::{super::plan::Job, *};
use anyhow::Context;
use exa_client_runtime::{
    input::{Capture, Panel},
    settings::Mode,
};

const BAR: &str = "exa:crowbar";
const KNIFE: &str = "exa:craft/stone_knife";
const CHEST: &str = "exa:chest";
const SHELF: &str = "exa:furniture/shelf";
const GRASS: &str = "exa:grass";
const DIRT: &str = "exa:dirt";
const WALL: [i32; 3] = [40, 20, 25];
const BACK: [i32; 3] = [40, 20, 24];

fn slot(r: &Run, id: &str) -> Result<usize> {
    r.c.game
        .frame()
        .world
        .inventory
        .slots
        .iter()
        .position(|s| s.as_ref().is_some_and(|s| s.item_id == id))
        .with_context(|| format!("Missing {id}"))
}

fn collect(r: &mut Run) -> Result<()> {
    r.capture()?;
    r.bare()?;
    r.forward(0., 16)?;
    r.forward(std::f32::consts::FRAC_PI_2, 29)?;
    for i in 0..7 {
        if i < 2 {
            r.sight([40.01, 25.5 + i as f32, 26.5])?;
        } else if i == 2 {
            r.forward(std::f32::consts::FRAC_PI_2, 7)?;
            r.look(std::f32::consts::PI, 1.45)?;
        }
        r.mine([40, 25 + i, 26], Some(PINE))?;
    }
    r.forward(std::f32::consts::PI, 2)?;
    r.look(0., -1.45)?;
    for (i, item) in [GRASS, DIRT, DIRT, DIRT, STONE, STONE]
        .into_iter()
        .enumerate()
    {
        let y = 24 - i as i32;
        r.mine([40, y, 26], Some(item))?;
        r.wait("Landing", |g| {
            let body = g.frame().world.authoritative_body();
            body.grounded && (body.position[1] - y as f32).abs() < 0.01
        })?;
    }
    r.look(0., 0.)?;
    r.mine(WALL, Some(STONE))?;
    ensure!(r.c.game.block_target() == Some(BACK));
    for (item, dest) in [(GRASS, 9), (DIRT, 10)] {
        let src = slot(r, item)?;
        let mut after = r.c.game.frame().world.inventory.clone();
        ensure!(src < 9 && after.slots[dest].is_none());
        after.slots.swap(src, dest);
        after.revision += 1;
        r.tap(Key::Tab)?;
        r.grid_click(src)?;
        r.grid_click(dest)?;
        r.wait("Soil moved to backpack", |g| {
            g.frame().world.inventory == after
        })?;
        r.tap(Key::Tab)?;
        r.capture()?;
    }
    Ok(())
}

struct Ledger {
    items: Bag,
    xp: [u8; 3],
    tools: BTreeMap<&'static str, [u8; 16]>,
    wear: u32,
}

impl Ledger {
    fn birth() -> Self {
        Self {
            items: [
                (BAR.into(), 1),
                ("exa:ration".into(), 2),
                ("exa:drinking_water".into(), 2),
                ("exa:bandage".into(), 2),
            ]
            .into(),
            xp: [0; 3],
            tools: BTreeMap::new(),
            wear: 0,
        }
    }

    fn verify(&mut self, r: &Run) -> Result<()> {
        let g = &r.c.game;
        let v = g.craft_state();
        let owner = v.owner.context("Missing progression")?;
        ensure!(
            owner.progression.generation() == 1
                && owner.progression.profession().is_none()
                && owner.active.is_none()
                && v.pending_id.is_none()
        );
        ensure!(
            v.skills.iter().map(|s| s.xp).eq(self.xp)
                && v.skills
                    .iter()
                    .map(|s| s.level)
                    .eq([u8::from(self.xp[0] >= 10), 0, 0])
        );
        ensure!(
            bag(g) == self.items,
            "Inventory mismatch at XP {:?}",
            self.xp
        );
        let w = g.frame().world;
        for (id, max) in [(BAR, 60), (HAMMER, 40), (KNIFE, 24)] {
            if !self.items.contains_key(id) {
                continue;
            }
            let tool = w.inventory.slots[slot(r, id)?]
                .as_ref()
                .and_then(|s| s.instance)
                .context("Missing tool instance")?;
            ensure!(
                w.item_registry
                    .as_ref()
                    .and_then(|reg| reg.get(id))
                    .and_then(|def| def.durability_max)
                    == Some(max)
            );
            ensure!(
                tool.uuid != [0; 16]
                    && *self.tools.entry(id).or_insert(tool.uuid) == tool.uuid
                    && tool.durability == max - if id == HAMMER { self.wear } else { 0 }
            );
        }
        ensure!(
            self.tools
                .values()
                .collect::<std::collections::BTreeSet<_>>()
                .len()
                == self.tools.len()
        );
        Ok(())
    }

    fn complete(&self) -> bool {
        let mut target = Self::birth().items;
        for (id, n) in [
            (KNIFE, 1),
            (HAMMER, 1),
            (CHEST, 1),
            (SHELF, 1),
            (PLANK, 8),
            (STONE, 1),
            (GRASS, 1),
            (DIRT, 3),
        ] {
            target.insert(id.to_owned(), n);
        }
        self.items == target && self.wear == 6 && self.xp == [24, 0, 2]
    }
}

fn review(r: &mut Run) -> Result<()> {
    use winit::keyboard::{Key, NamedKey};
    ensure!(r.frame()?.has("F1 开局回顾"));
    for expanded in [true, false] {
        let ui = &mut r.c.ui;
        for pressed in [true, false] {
            ui.input.key(
                &Key::Named(NamedKey::F1),
                None,
                pressed,
                false,
                false,
                &ui.platform,
            );
        }
        let layout = r.frame()?;
        ensure!(layout.has("食物 2  饮用水 2  绷带 2") == expanded);
        ensure!(layout.has("F1 开局回顾") != expanded && !layout.has("天亮了"));
    }
    Ok(())
}

fn play(r: &mut Run, save: &Path) -> Result<()> {
    r.enter(0)?;
    ensure!(r.frame()?.has("开局目标 0/5"));
    ensure!(!r.start.paths.settings.exists());
    let mut ledger = Ledger::birth();
    ledger.verify(r)?;
    collect(r)?;
    for (id, n) in [(PINE, 7), (STONE, 3), (GRASS, 1), (DIRT, 3)] {
        change(&mut ledger.items, id, n)?;
    }
    ledger.verify(r)?;
    ledger.practice(r)?;
    review(r)?;
    ensure!(r.c.ui.file.values.survival_tutorial_complete);
    storage::round_trip(r)?;
    ledger.verify(r)?;
    ledger.finish(r)?;
    r.bare()?;
    r.look(std::f32::consts::FRAC_PI_2, 0.)?;
    r.mine([41, 20, 26], Some(STONE))?;
    change(&mut ledger.items, STONE, 1)?;
    ledger.verify(r)?;
    ensure!(ledger.complete());
    let f = r.c.game.frame();
    let before = f.world.inventory.slots.clone();
    let (generation, source) = (f.generation, f.frontier_source);
    let identity = generated_id(&read(&save.join("1.uuid"), 37)?)?;
    let effects = r.c.game.disconnect();
    r.c.apply(effects, &Forbidden);
    r.wait("Practice shutdown", |g| {
        let f = g.frame();
        f.flow == Flow::Home && !f.connected && !f.local_running && !f.shutdown_pending
    })?;
    ensure!(stop(save)? == identity);
    ensure!(r.start.open_settings()?.values.survival_tutorial_complete);
    let effects = r.c.game.start(&r.start, Mode::Survival)?;
    r.c.apply(effects, &Forbidden);
    r.enter(0)?;
    review(r)?;
    let f = r.c.game.frame();
    ensure!(
        f.generation > generation
            && f.frontier_source != source
            && f.world.inventory.slots == before
            && f.world.inventory.revision == 0
    );
    ensure!(generated_id(&read(&save.join("1.uuid"), 37)?)? == identity);
    ledger.verify(r)?;
    r.capture()?;
    r.look(0., 0.)?;
    ensure!(
        r.c.game.block_target() == Some(BACK)
            && r.c.game.frame().world.terrain.get(WALL) == 0
            && r.c
                .game
                .inventory()
                .context("Missing inventory")?
                .target()
                .is_none()
    );
    r.tap(Key::Tab)?;
    r.tap(Key::C)?;
    r.choose("职业与技能", None)?;
    ensure!(
        r.c.game
            .craft_state()
            .skills
            .iter()
            .all(|s| s.select.is_some())
            && r.frame()?.has("未选择职业"),
        "Profession choice unavailable"
    );
    eprintln!("Reopened natural survival, three tool IDs and all slots unchanged, XP {:?}, hammer wear {}",ledger.xp,ledger.wear);
    Ok(())
}

#[test]
#[ignore = "Requires a fresh EXA_PRACTICE_RUN and exclusive single-player IPv4 TLS QUIC"]
fn natural_crafting() -> Result<()> {
    fresh_survival("m9o-world", "EXA_PRACTICE_RUN", play)
}
