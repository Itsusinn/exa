use super::*;
use exa_native_renderer::{actors::Actors, miniatures};
use winit::{
    event::{ElementState, MouseButton},
    keyboard::ModifiersState,
};

fn select(r: &mut Run, item: &str) -> Result<()> {
    let i = slot(r, item)? as u8;
    ensure!(i < 9);
    r.tap(Key::Digit(i + 1))?;
    r.wait("Hotbar selection", |g| {
        g.frame().world.inventory.selected == i
    })
}

fn hands(r: &mut Run) -> Result<()> {
    let mut actors = Actors::new(true, true);
    r.look(0., 1.15)?;
    for (item, wear) in [(HAMMER, "38/40"), (KNIFE, "24/24")] {
        select(r, item)?;
        for _ in 0..14 {
            let layout = r.frame()?;
            let g = &r.c.game;
            let eye = g.camera().context("Missing camera")?.eye;
            let f = g.frame();
            actors.update_view(&f.render(), eye, 1. / 60., true, None);
            ensure!(
                actors.hand_visible() && actors.held_item() == Some(miniatures::Key::Item(item))
            );
            ensure!(
                layout.has(&format!("{}  ·  耐久 {wear}", f.world.item_label(item))),
                "Missing held {item} caption"
            );
        }
    }
    r.look(0., 0.)
}

fn chest(r: &mut Run, revision: u64, full: bool) -> Result<()> {
    ensure!(
        r.c.game.block_target() == Some(WALL)
            && r.c
                .game
                .inventory()
                .context("No inventory")?
                .target()
                .is_some()
    );
    r.tap(Key::E)?;
    r.wait("Open placed chest", |g| g.frame().world.container.is_some())?;
    r.frame()?;
    let w = r.c.game.frame().world;
    let c = w.container.as_ref().context("Lost open chest")?;
    ensure!(
        r.c.ui.world.ui.panel == Panel::Chest && c.position == WALL && c.revision == revision,
        "Unexpected chest at {:?}, revision {}, expected {revision}",
        c.position,
        c.revision
    );
    if full {
        ensure!(c.items.len() == 1 && c.items[0].item_id == PLANK && c.items[0].quantity == 10);
    } else {
        ensure!(c.items.is_empty());
    }
    Ok(())
}

fn shift(r: &mut Run, deposit: bool) -> Result<()> {
    let w = r.c.game.frame().world;
    let rev = w.inventory.revision;
    let storage = w.container.as_ref().unwrap().revision;
    let n = if deposit { slot(r, PLANK)? + 1 } else { 1 };
    ensure!(n <= 9);
    let p = r
        .frame()?
        .inventory_key(n, deposit)
        .context("Missing transfer cell")?;
    r.point(p);
    r.c.ui.input.modifiers(ModifiersState::SHIFT);
    for edge in [ElementState::Pressed, ElementState::Released] {
        ensure!(r.frame()?.inventory_key(n, deposit) == Some(p));
        r.button(MouseButton::Left, edge);
    }
    r.frame()?;
    r.c.ui.input.modifiers(ModifiersState::empty());
    r.wait("Plank transfer", |g| {
        let w = g.frame().world;
        w.inventory.revision == rev + 1
            && w.container
                .as_ref()
                .is_some_and(|c| c.position == WALL && c.revision == storage + 1)
    })?;
    let items = &r.c.game.frame().world.container.as_ref().unwrap().items;
    let stock = bag(&r.c.game);
    if deposit {
        ensure!(
            items.len() == 1
                && items[0].item_id == PLANK
                && items[0].quantity == 10
                && !stock.contains_key(PLANK)
        );
    } else {
        ensure!(items.is_empty() && stock.get(PLANK) == Some(&10));
    }
    r.tap(Key::Escape)?;
    r.wait("Close storage", |g| g.frame().world.container.is_none())?;
    r.capture()
}

pub(super) fn round_trip(r: &mut Run) -> Result<()> {
    hands(r)?;
    select(r, CHEST)?;
    ensure!(r.c.game.block_target() == Some(BACK));
    let before = r.c.game.frame().world.inventory.clone();
    r.right();
    r.wait("Place one chest", |g| {
        g.frame().world.inventory.revision == before.revision + 1 && g.block_target() == Some(WALL)
    })?;
    ensure!(bag(&r.c.game).get(CHEST) == Some(&1));
    r.bare()?;
    // A newly placed chest starts one revision beyond any retired chest at the same cell.
    chest(r, 1, false)?;
    shift(r, true)?;
    let locked = r.c.game.frame().world.inventory.clone();
    let request = r.c.game.craft_state().owner.unwrap().request_id;
    r.tap(Key::Tab)?;
    r.tap(Key::C)?;
    jobs::shelf(r, jobs::Gate::Stored)?;
    r.tap(Key::Tab)?;
    r.capture()?;
    ensure!(
        r.c.game.block_target() == Some(WALL) && r.c.game.frame().world.container_error.is_empty()
    );
    r.button(MouseButton::Left, ElementState::Pressed);
    r.button(MouseButton::Left, ElementState::Released);
    r.wait("Nonempty protection", |g| {
        g.frame().world.container_error.contains("取空")
    })?;
    ensure!(
        r.c.game.frame().world.inventory == locked
            && r.c.game.craft_state().owner.unwrap().request_id == request
    );
    chest(r, 2, true)?;
    shift(r, false)?;
    r.mine(WALL, Some(CHEST))?;
    let w = r.c.game.frame().world;
    ensure!(
        w.inventory.slots == before.slots
            && w.inventory.revision == before.revision + 4
            && r.c.game.block_target() == Some(BACK)
    );
    eprintln!(
        "Chest placed, ten planks excluded from crafting, mining denied, both stacks recovered"
    );
    Ok(())
}
