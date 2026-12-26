use super::*;

const BOARD: Job = ("plank_from_pine_log", 60, 0, &[(PLANK, 4), (PINE, -1)]);
const MALLET: Job = (
    "craft_stone_hammer",
    120,
    0,
    &[(HAMMER, 1), (STONE, -2), (PLANK, -1)],
);
const BLADE: Job = (
    "craft_stone_knife",
    81,
    0,
    &[(KNIFE, 1), (STONE, -1), (PLANK, -1)],
);
const CRATE: Job = ("craft_chest", 108, 1, &[(CHEST, 1), (PLANK, -8)]);
const RACK: Job = ("craft_shelf", 135, 2, &[(SHELF, 1), (PLANK, -8)]);
const TAKE_APART: Job = ("dismantle_chest", 68, 2, &[(PLANK, 6), (CHEST, -1)]);

#[derive(Clone, Copy)]
pub(super) enum Gate {
    Skill,
    Ready,
    Stored,
}

fn search(r: &mut Run) -> Result<()> {
    use winit::event::{ElementState, MouseButton};
    let hint = "搜索名称、材料或工具";
    let center = r.frame()?.hit(hint).context("Missing recipe search")?;
    r.point(center);
    r.frame()?;
    r.button(MouseButton::Left, ElementState::Pressed);
    r.frame()?;
    r.button(MouseButton::Left, ElementState::Released);
    r.frame()?;
    ensure!(r.c.ui.editing());
    Ok(())
}

pub(super) fn shelf(r: &mut Run, gate: Gate) -> Result<()> {
    let (level, have, reason) = match gate {
        Gate::Skill => (0, 11, Some("技能等级不足")),
        Gate::Ready => (1, 19, None),
        Gate::Stored => (1, 0, Some("随身材料不足")),
    };
    let g = &r.c.game;
    let row = g
        .craft_catalog()
        .ok()
        .and_then(|rows| rows.iter().find(|x| x.id == "exa:craft_shelf"))
        .context("Missing shelf")?;
    ensure!(
        row.current_level == level
            && row.required_level == 1
            && row.prepare.is_some() == reason.is_none()
    );
    ensure!(
        row.materials.len() == 1
            && row.materials[0].item_id == PLANK
            && row.materials[0].required == 8
            && row.materials[0].have == have
    );
    ensure!(
        row.reason
            .as_deref()
            .zip(reason)
            .is_some_and(|(s, expected)| s.contains(expected))
            || (row.reason.is_none() && reason.is_none())
    );
    let w = g.frame().world;
    let name = w.item_label(SHELF).to_string();
    let label = format!("{name} ×1  ·  {}", w.item_label(PLANK));
    // A restored scroll offset can put the shelf above or below the viewport.
    r.choose("制作  ", None)?;
    search(r)?;
    r.command_key(Key::Other(41), Some(&name))?;
    r.frame()?;
    r.command_key(Key::Enter, None)?;
    r.frame()?;
    ensure!(!r.c.ui.editing() && r.c.ui.world.ui.panel == Panel::Craft);
    r.choose(&label, None)?;
    let l = r.frame()?;
    ensure!(
        l.has(&format!("{have} / 8")) && reason.is_none_or(|expected| l.has(expected)),
        "Missing shelf material or eligibility detail"
    );
    Ok(())
}

impl Ledger {
    fn charge(&mut self, job: Job) -> Result<()> {
        for &(id, n) in job.3 {
            change(&mut self.items, id, n)?;
        }
        self.wear += job.2;
        self.xp[if job.0 == MALLET.0 { 2 } else { 0 }] += 2;
        Ok(())
    }

    fn craft_one(&mut self, r: &mut Run, job: Job) -> Result<()> {
        if r.c.ui.world.ui.panel == Panel::None {
            if r.c.game.capture() == Capture::Free {
                r.capture()?;
            }
            r.tap(Key::Tab)?;
            r.tap(Key::C)?;
        }
        ensure!(r.c.ui.world.ui.panel == Panel::Craft);
        if self.xp == [0; 3] {
            let page = r.frame()?;
            ensure!(page.has("木板 ×4  ·  松木  ·  可准备") && page.has("准备制作"));
            search(r)?;
            r.command_key(Key::C, Some("c"))?;
            r.command_key(Key::Slash, Some("/"))?;
            r.command_key(Key::Space, Some(" "))?;
            r.frame()?;
            ensure!(
                r.frame()?.has("没有匹配的配方")
                    && r.c.ui.editing()
                    && r.c.ui.world.ui.panel == Panel::Craft,
                "Search input escaped to the panel"
            );
            r.command_key(Key::Escape, None)?;
            ensure!(r.frame()?.has("没有匹配的配方") && !r.c.ui.editing());
        }
        let source = if job.0 == TAKE_APART.0 {
            Some((slot(r, CHEST)? as u8, CHEST, 2))
        } else {
            None
        };
        r.run_job(job, source, job.0 == MALLET.0)
            .with_context(|| format!("Practice recipe {}", job.0))?;
        if let Some((i, _, _)) = source {
            ensure!(
                slot(r, CHEST)? == usize::from(i)
                    && r.c.game.frame().world.inventory.slots[i as usize]
                        .as_ref()
                        .is_some_and(|s| s.quantity == 1)
            );
        }
        self.charge(job)?;
        self.verify(r)
    }

    pub(super) fn practice(&mut self, r: &mut Run) -> Result<()> {
        for i in 0..7 {
            let mut job = BOARD;
            if i >= 5 {
                job.1 = 54;
            }
            self.craft_one(r, job)?;
            if i == 0 {
                let page = r.frame()?;
                ensure!(
                    page.has("石刀 ×1（新工具）  ·  可准备") && page.has("石块　3 / 1"),
                    "Knife was not selected after first plank"
                );
            }
            if i == 2 {
                self.craft_one(r, MALLET)?;
                ensure!(r.c.ui.world.ui.panel == Panel::None);
                r.capture()?;
                r.tap(Key::Tab)?;
                r.tap(Key::C)?;
                shelf(r, Gate::Skill)?;
            } else if i == 4 {
                shelf(r, Gate::Ready)?;
            }
        }
        ensure!(!r.c.ui.file.values.survival_tutorial_complete);
        self.craft_one(r, BLADE)?;
        ensure!(r.c.ui.file.values.survival_tutorial_complete);
        for job in [CRATE, CRATE] {
            self.craft_one(r, job)?;
        }
        ensure!(self.items.get(PLANK) == Some(&10) && self.items.get(CHEST) == Some(&2));
        r.tap(Key::Tab)?;
        r.capture()
    }

    pub(super) fn finish(&mut self, r: &mut Run) -> Result<()> {
        for job in [RACK, TAKE_APART] {
            self.craft_one(r, job)?;
        }
        r.tap(Key::Tab)?;
        r.capture()
    }
}

#[test]
fn natural_balance_requires_one_chest_and_six_wear() -> Result<()> {
    let mut l = Ledger::birth();
    for (id, n) in [(PINE, 7), (GRASS, 1), (DIRT, 3), (STONE, 3)] {
        change(&mut l.items, id, n)?;
    }
    for job in [
        BOARD, BOARD, BOARD, MALLET, BOARD, BOARD, BOARD, BOARD, BLADE, CRATE, CRATE, RACK,
        TAKE_APART,
    ] {
        l.charge(job)?;
    }
    ensure!(!l.complete());
    change(&mut l.items, STONE, 1)?;
    ensure!(l.complete());
    l.wear -= 2;
    ensure!(!l.complete());
    l.wear += 2;
    change(&mut l.items, CHEST, -1)?;
    ensure!(!l.complete());
    Ok(())
}
