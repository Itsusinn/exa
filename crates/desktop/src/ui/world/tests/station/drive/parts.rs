use super::{
    super::plan::Job, bag, change, Bag, Key, Run, AXLE, FRAME, HAMMER, IRON, PINE, PLANK, SEAT,
    STONE,
};
use anyhow::{ensure, Context, Result};
use exa_client_runtime::input::Panel;

const BOARD: Job = ("plank_from_pine_log", 60, 0, &[(PLANK, 4), (PINE, -1)]);
const SHAFT: Job = (
    "vehicle_axle",
    120,
    2,
    &[(AXLE, 1), (PLANK, -1), (IRON, -2)],
);
const PARTS: [Job; 8] = [
    BOARD,
    BOARD,
    BOARD,
    (
        "craft_stone_hammer",
        120,
        0,
        &[(HAMMER, 1), (STONE, -2), (PLANK, -1)],
    ),
    (
        "vehicle_frame",
        180,
        3,
        &[(FRAME, 1), (PLANK, -4), (IRON, -2)],
    ),
    SHAFT,
    SHAFT,
    (
        "vehicle_seat",
        120,
        2,
        &[(SEAT, 1), (PLANK, -3), (IRON, -1)],
    ),
];

fn stock(b: &Bag, wear: u32) -> Result<()> {
    for (id, count) in [
        (PLANK, 2),
        (IRON, 20),
        (STONE, 8),
        (FRAME, 1),
        (AXLE, 2),
        (SEAT, 1),
        (HAMMER, 1),
    ] {
        ensure!(b.get(id) == Some(&count), "Unexpected balance of {id}");
    }
    ensure!(!b.contains_key(PINE) && wear == 9);
    Ok(())
}

impl Run {
    pub(super) fn make_parts(&mut self) -> Result<()> {
        self.tap(Key::Tab)?;
        self.tap(Key::C)?;
        ensure!(self.c.ui.world.ui.panel == Panel::Craft);
        let mut expected = bag(&self.c.game);
        let mut tool = None;
        let mut wear = 0;
        for job in PARTS {
            self.job(job).with_context(|| format!("Craft {}", job.0))?;
            for &(id, delta) in job.3 {
                change(&mut expected, id, delta)?;
            }
            ensure!(
                bag(&self.c.game) == expected,
                "Wrong inventory after {}",
                job.0
            );
            wear += job.2;
            if expected.contains_key(HAMMER) {
                let inv = &self.c.game.frame().world.inventory;
                let instance = inv
                    .slots
                    .iter()
                    .flatten()
                    .find(|s| s.item_id == HAMMER)
                    .and_then(|s| s.instance)
                    .context("Missing hammer instance")?;
                ensure!(
                    instance.uuid != [0; 16]
                        && *tool.get_or_insert(instance.uuid) == instance.uuid
                        && instance.durability == 40 - wear
                );
            }
        }
        stock(&expected, wear)?;
        eprintln!("After crafting {expected:?}, hammer {}/40", 40 - wear);
        self.tap(Key::Tab)?;
        ensure!(self.c.ui.world.ui.panel == Panel::None);
        self.capture()
    }
}

#[test]
fn natural_recipe_balance_rejects_extra_parts_and_stale_wear() -> Result<()> {
    let mut items = Bag::from([(PINE.into(), 3), (IRON.into(), 27), (STONE.into(), 10)]);
    let mut wear = 0;
    for job in PARTS {
        for &(id, delta) in job.3 {
            change(&mut items, id, delta)?;
        }
        wear += job.2;
    }
    stock(&items, wear)?;
    ensure!(stock(&items, wear - 2).is_err());
    change(&mut items, AXLE, 1)?;
    ensure!(stock(&items, wear).is_err() && change(&mut items, PINE, -1).is_err());
    Ok(())
}
