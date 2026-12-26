use super::*;
use warehouse::aisle;
use winit::event::{ElementState, MouseButton};

fn mine(r: &mut Run, cell: [i32; 3], item: &str) -> Result<()> {
    r.cooldown()?;
    let w = r.c.game.frame().world;
    ensure!(
        r.c.game.block_target() == Some(cell)
            && w.item_registry
                .as_ref()
                .and_then(|reg| reg.block_item_id(w.terrain.get(cell)))
                == Some(item)
    );
    r.button(MouseButton::Left, ElementState::Pressed);
    r.button(MouseButton::Left, ElementState::Released);
    Ok(())
}

fn loot(r: &mut Run, b: &mut Book, item: &str) -> Result<()> {
    ensure!(r.c.game.frame().world.container_error.is_empty());
    mine(r, BOX, item)?;
    r.wait("Nonempty toolbox rejection", |g| {
        g.frame().world.container_error.contains("取空")
    })?;
    b.check(r)?;
    ensure!(r.c.game.block_target() == Some(BOX));
    r.tap(Key::E)?;
    r.wait("Keep toolbox", |g| g.frame().world.container.is_some())?;
    ensure!(r.frame()?.has("工具箱"), "Missing toolbox title");
    let w = r.c.game.frame().world;
    let chest = w.container.as_ref().context("Missing toolbox")?;
    ensure!(chest.position == BOX && chest.revision == 0 && chest.items.len() == 1);
    let bar = &chest.items[0];
    let tool = bar.instance.context("Missing worn tool")?;
    ensure!(
        bar.item_id == BAR
            && bar.quantity == 1
            && tool.durability == 35
            && format!("{:032x}", u128::from_be_bytes(tool.uuid)) == LOOT
    );
    aisle::shift_click(r, BOX, || Ok(()))?;
    r.wait("Single transfer", |g| {
        let w = g.frame().world;
        w.inventory.revision == 1
            && w.container
                .as_ref()
                .is_some_and(|s| s.position == BOX && s.revision == 1 && s.items.is_empty())
    })?;
    b.slots
        .as_array_mut()
        .unwrap()
        .insert(4, json!([4, BAR, 1, LOOT, 35]));
    b.revision += 1;
    b.check(r)?;
    aisle::close(r)?;
    r.capture()?;
    eprintln!("Protected nonempty toolbox, recovered one worn crowbar");
    Ok(())
}

pub(super) fn visit(r: &mut Run, b: &mut Book, role: usize, reopened: bool) -> Result<()> {
    let (cell, item) = if role == 1 {
        (BED, "exa:furniture/bed")
    } else {
        (BOX, "exa:furniture/toolbox")
    };
    let [x, y, z] = cell.map(|a| a as f32);
    ensure!(r
        .c
        .game
        .frame()
        .world
        .authoritative_body()
        .position
        .into_iter()
        .zip([x + 2.5, y, z + 0.5])
        .all(|(p, q)| (p - q).abs() < 0.1));
    r.capture()?;
    r.aim_at([x + 0.5, y + 0.25, z + 0.5])?;
    if reopened {
        let w = r.c.game.frame().world;
        ensure!([BED, BOX]
            .into_iter()
            .all(|p| w.terrain.get(p) == 0 && r.c.game.block_target() != Some(p)));
        return Ok(());
    }
    if role == 2 {
        loot(r, b, item)?;
    }
    mine(r, cell, item)?;
    b.revision += 1;
    r.wait("Salvage furnishing", |g| {
        let w = g.frame().world;
        w.inventory.revision == b.revision
            && w.terrain.get(cell) == 0
            && g.block_target() != Some(cell)
    })?;
    b.slots
        .as_array_mut()
        .unwrap()
        .insert(5, json!([5, item, 1, "", 0]));
    b.check(r)?;
    eprintln!("Recovered {item} at {cell:?}");
    Ok(())
}
