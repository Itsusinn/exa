use super::*;
use crate::ui::world::Request;
use winit::{
    event::{ElementState, MouseButton},
    keyboard::ModifiersState,
};

pub(super) const CHEST: [i32; 3] = [-256, 29, -77];
pub(super) const FEET: [[f32; 3]; 2] = [[-253.5, 29., -76.5], [-254.5, 29., -75.5]];

pub(super) fn open(p: &Peer<'_>, r: &mut Run, empty: bool) -> Result<()> {
    let w = r.c.game.frame().world;
    ensure!(w
        .body
        .position
        .into_iter()
        .zip(FEET[p.index])
        .all(|(a, b)| (a - b).abs() < 0.05));
    if r.c.game.capture() == Capture::Free {
        r.capture()?;
    }
    r.aim_at([-255.5, 29.25, -76.5])?;
    r.tap(Key::E)?;
    r.wait("Warehouse toolbox", |g| {
        g.inventory()
            .and_then(|i| i.container())
            .is_some_and(|s| s.position == CHEST)
    })?;
    let layout = r.frame()?;
    ensure!(
        r.c.ui.world.ui.panel == Panel::Chest && layout.has("工具箱"),
        "Missing toolbox title"
    );
    let items = r.c.game.inventory().context("Missing inventory")?;
    ensure!(items.container_name() == Some("工具箱"), "Wrong container");
    let chest = items.container().context("Missing toolbox")?;
    ensure!(chest.position == CHEST && chest.revision == u64::from(empty));
    if empty {
        ensure!(chest.items.is_empty());
    } else {
        ensure!(chest.items.len() == 1);
        let item = &chest.items[0];
        let tool = item.instance.context("Missing tool instance")?;
        ensure!(
            item.quantity == 1
                && item.item_id == "exa:crowbar"
                && format!("{:032x}", u128::from_be_bytes(tool.uuid)) == p.stock.tool
                && u64::from(tool.durability) == p.stock.wear
        );
    }
    Ok(())
}

pub(in super::super) fn close(r: &mut Run) -> Result<()> {
    r.tap(Key::Escape)?;
    r.wait("Closed toolbox", |g| g.frame().world.container.is_none())?;
    ensure!(r.c.ui.world.ui.panel == Panel::None && r.c.game.capture() == Capture::Free);
    Ok(())
}

pub(in super::super) fn shift_click(
    r: &mut Run,
    chest: [i32; 3],
    before: impl FnOnce() -> Result<()>,
) -> Result<()> {
    let key = r
        .frame()?
        .inventory_key(1, false)
        .context("Missing first slot")?;
    r.point(key);
    r.c.ui.input.modifiers(ModifiersState::SHIFT);
    for _ in 0..3 {
        ensure!(r.frame()?.inventory_key(1, false) == Some(key));
    }
    r.button(MouseButton::Left, ElementState::Pressed);
    ensure!(r.frame()?.inventory_key(1, false) == Some(key));
    before()?;
    // Neither participant polls the transport between pressing and dispatch.
    let c = &r.c;
    let w = c.game.frame().world;
    ensure!(
        w.inventory.revision == 0
            && w.container
                .as_ref()
                .is_some_and(|s| s.position == chest && s.revision == 0 && s.items.len() == 1)
    );
    r.button(MouseButton::Left, ElementState::Released);
    let c = &mut r.c;
    let (mut out, request) = c.ui.layout(&mut c.game, [1280, 800], 1.);
    out.full.textures_delta.clear();
    let Some(action @ Request::Items(_)) = request else {
        anyhow::bail!("No quick transfer")
    };
    let effects = action.dispatch(&mut c.ui, &mut c.game);
    ensure!(
        matches!(effects.dispatch, Some(Ok(()))),
        "Could not submit transfer"
    );
    c.apply(effects, &Forbidden);
    c.sync_ui(&Forbidden);
    ensure!(!c.finish_ui(out, false, None, &Forbidden));
    c.ui.input.modifiers(ModifiersState::empty());
    eprintln!("Submitted Shift-click at {key:?} with container and inventory revisions 0");
    Ok(())
}

pub(super) fn compete(p: &Peer<'_>, r: &mut Run) -> Result<bool> {
    let w = r.c.game.frame().world;
    let s = w.survival.as_ref().unwrap();
    ensure!(w.hp == 2 && s.needs.water == 0 && s.needs.damage_in > 0 && s.life.generation == 1);
    let mut expected = p.stock.kit(p.index);
    ensure!(bag(r) == expected);
    open(p, r, false)?;
    shift_click(r, CHEST, || barrier(p.user, p.other, "pressed"))?;
    r.wait("Transfer or conflict", |g| {
        let w = g.frame().world;
        w.container
            .as_ref()
            .is_some_and(|s| s.position == CHEST && s.revision == 1 && s.items.is_empty())
            && (w.inventory.revision > 0 || !w.container_error.is_empty())
    })?;
    let w = r.c.game.frame().world;
    let winner = w.inventory.revision == 1;
    if winner {
        ensure!(w.container_error.is_empty());
        expected.as_array_mut().unwrap().insert(3, p.stock.loot(3));
    } else {
        ensure!(
            w.inventory.revision == 0 && w.container_error.contains("箱子内容已变化"),
            "Expected stale chest rejection"
        );
    }
    let feedback = r.frame()?;
    ensure!(
        feedback.has("已取出 撬棍 ×1") == winner && feedback.has("箱子内容已变化") != winner,
        "Transfer feedback disagrees with the published inventory"
    );
    ensure!(bag(r) == expected, "Incorrect post-transfer ownership");
    eprintln!("Toolbox empty at revision 1, won {winner}");
    close(r)?;
    Ok(winner)
}

fn wait_bag(r: &mut Run, dead: bool) -> Result<()> {
    let until = Instant::now() + Duration::from_secs(75);
    while Instant::now() < until {
        r.frame()?;
        let w = r.c.game.frame().world;
        let s = w.survival.as_ref().context("No current life")?;
        if s.remains.is_empty() {
            continue;
        }
        ensure!(w.dead() == dead && s.death_cause.is_some() == dead && s.life.generation == 1);
        ensure!(
            s.remains.len() == 1 && s.remains[0].stacks == 5 && (dead || s.remains[0].reachable)
        );
        return Ok(());
    }
    anyhow::bail!("Timed out waiting for warehouse bag")
}

pub(super) fn succeed(p: &Peer<'_>, r: &mut Run) -> Result<()> {
    r.allow_death = true;
    wait_bag(r, true)?;
    let ui = r.frame()?;
    let w = r.c.game.frame().world;
    ensure!(w.hp == 0 && w.inventory.is_empty() && r.c.game.capture() == Capture::Free);
    ensure!(
        ui.has("第 1 代结束 · 脱水"),
        "Missing private dehydration cause"
    );
    barrier(p.user, p.other, "bag")?;
    r.wait("Helper recovery", |g| {
        g.frame()
            .world
            .survival
            .as_ref()
            .is_some_and(|s| s.remains.is_empty())
    })?;
    r.choose("创建下一代角色", None)?;
    r.wait("New life near spawn", |g| {
        let w = g.frame().world;
        !w.dead()
            && w.survival
                .as_ref()
                .is_some_and(|s| s.life.generation == 2 && s.needs.near_spawn)
            && w.terrain.blocks.len() == 392
            && w.body.grounded
    })?;
    r.allow_death = false;
    ensure!(r.c.game.capture() == Capture::Free);
    Ok(())
}

pub(super) fn rescue(p: &Peer<'_>, r: &mut Run) -> Result<()> {
    r.capture()?;
    r.tap(Key::Digit(3))?;
    r.wait("Select drinking water", |g| {
        g.frame().world.inventory.selected == 2
    })?;
    r.tap(Key::U)?;
    r.wait("Drank water", |g| {
        g.frame()
            .world
            .survival
            .as_ref()
            .is_some_and(|s| s.needs.water > 0 && s.needs.damage_in == 0)
    })?;
    let mut expected = p.stock.kit(p.index);
    expected[2][2] = json!(1);
    ensure!(bag(r) == expected);
    wait_bag(r, false)?;
    ensure!(
        r.c.game.frame().world.hp == 2 && r.frame()?.has("G 拾取遗物包 · 5 格"),
        "Missing five-stack hint or unexpected HP"
    );
    barrier(p.user, p.other, "bag")?;
    r.tap(Key::G)?;
    r.wait("Recovered five stacks", |g| {
        let w = g.frame().world;
        w.inventory.revision == 2 && w.survival.as_ref().is_some_and(|s| s.remains.is_empty())
    })?;
    Ok(())
}
