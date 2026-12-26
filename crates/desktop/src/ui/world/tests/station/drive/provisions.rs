//! Play the first life on unmodified terrain. Validate owner receipts and the actual HUD.
mod aid;
mod shelter;

use super::*;
use anyhow::Context;
use exa_client_runtime::{
    input::{Capture, Panel},
    inventory::{Body, Gather},
    settings::Mode,
};
use winit::event::{ElementState, MouseButton};

fn body(r: &Run) -> Result<Body<'_>> {
    r.c.game
        .inventory()
        .and_then(|v| v.body())
        .context("No survival vitals")
}

fn receipt(r: &mut Run, id: u64, revision: u64, prefix: &str) -> Result<()> {
    r.wait("Survival request", |g| {
        g.inventory()
            .and_then(|v| v.body())
            .is_some_and(|b| b.needs.request_id >= id)
    })?;
    let n = body(r)?.needs;
    ensure!(
        n.request_id == id && n.feedback.starts_with(prefix),
        "Unexpected response to request {id}"
    );
    let actual = r.c.game.frame().world.inventory.revision;
    ensure!(
        actual == revision,
        "Inventory revision {actual}, expected {revision}"
    );
    eprintln!(
        "Survival request {id}, revision {actual}, food {}, water {}, fatigue {}",
        n.food, n.water, n.fatigue
    );
    Ok(())
}

fn aim(r: &mut Run, action: Gather) -> Result<()> {
    for pitch in [-1.4, -1., -0.8, -0.6] {
        for i in 0..16 {
            r.look(std::f32::consts::TAU * i as f32 / 16., pitch)?;
            if r.c.game.inventory().and_then(|v| v.gather_hint()) == Some(action) {
                return Ok(());
            }
        }
    }
    anyhow::bail!("No natural target for {action:?}")
}

fn click(r: &mut Run, label: &str) -> Result<()> {
    // Keep the pointer fixed. The pressed style moves the label by one logical point.
    let id = body(r)?.needs.request_id;
    let p = r
        .frame()?
        .hit(label)
        .with_context(|| format!("Missing inventory action {label:?}"))?;
    r.point(p);
    for _ in 0..12 {
        ensure!(
            r.frame()?.hit(label) == Some(p),
            "Unstable inventory action"
        );
    }
    r.button(MouseButton::Left, ElementState::Pressed);
    let held = r
        .frame()?
        .hit(label)
        .context("Inventory action lost during click")?;
    ensure!(held.y == p.y && (held.x - p.x).abs() <= 1. && body(r)?.needs.request_id == id);
    r.button(MouseButton::Left, ElementState::Released);
    r.frame()?;
    Ok(())
}

fn supplies(r: &mut Run) -> Result<()> {
    r.enter(0)?;
    r.capture()?;
    let w = r.c.game.frame().world;
    let mut expected = w.inventory.slots.clone();
    let items = [
        (0, "exa:crowbar", 1, 0),
        (1, "exa:ration", 2, 1),
        (2, "exa:drinking_water", 2, 1),
        (8, "exa:bandage", 2, 2),
    ];
    ensure!(w.inventory.revision == 0 && expected.iter().flatten().count() == 4);
    for (i, id, initial, extra) in items {
        let s = expected[i].as_mut().context("Missing starter stack")?;
        ensure!(
            s.item_id == id && s.quantity == initial,
            "Unexpected starter slot {i}"
        );
        s.quantity += extra;
    }
    let n = body(r)?.needs;
    ensure!(n.request_id == 0 && n.near_spawn && n.claim_in == 0 && n.forage_in == 0);
    let hud = r.frame()?;
    ensure!(
        hud.has("K 领食水与绷带") && hud.has("饱食") && hud.has("水分"),
        "Missing spawn HUD"
    );
    r.tap(Key::K)?;
    receipt(r, 1, 1, "已领取口粮和饮用水")?;
    ensure!(r.c.game.frame().world.inventory.slots == expected && body(r)?.needs.claim_in > 0);
    r.tap(Key::Digit(3))?;
    r.wait("First thirst", |g| {
        g.frame().world.inventory.selected == 2
            && g.inventory()
                .and_then(|v| v.body())
                .is_some_and(|b| b.needs.water < 10000)
    })?;
    let hud = r.frame()?;
    ensure!(
        !hud.has("U 饮水") && !hud.has("K 领食水与绷带") && hud.has("溢出"),
        "Wrong water or claim shortcut"
    );
    r.tap(Key::U)?;
    receipt(r, 2, 2, "已使用 饮用水")?;
    expected[2].as_mut().unwrap().quantity -= 1;
    ensure!(r.c.game.frame().world.inventory.slots == expected && body(r)?.needs.water >= 9998);

    r.tap(Key::Tab)?;
    ensure!(r.c.ui.world.ui.panel == Panel::Inventory && r.c.game.capture() == Capture::Free);
    r.wait("First hunger", |g| {
        g.inventory()
            .and_then(|v| v.body())
            .is_some_and(|b| b.needs.food < 10000)
    })?;
    r.grid_click(1)?;
    ensure!(
        r.frame()?.hit("食用一份").is_some(),
        "Missing ration button"
    );
    r.tap(Key::U)?;
    r.drain()?;
    ensure!(body(r)?.needs.request_id == 2 && r.c.game.frame().world.inventory.slots == expected);
    ensure!(r.frame()?.has("溢出"));
    click(r, "食用一份")?;
    receipt(r, 3, 3, "已使用 口粮")?;
    expected[1].as_mut().unwrap().quantity -= 1;
    ensure!(r.c.game.frame().world.inventory.slots == expected && body(r)?.needs.food >= 9998);
    r.tap(Key::Tab)?;
    r.capture()?;
    r.tap(Key::Digit(1))?;
    r.wait("Renewed thirst", |g| {
        g.frame().world.inventory.selected == 0
            && g.inventory()
                .and_then(|v| v.body())
                .is_some_and(|b| b.needs.water < 10000)
    })?;
    aim(r, Gather::Drink)?;
    ensure!(!r.frame()?.has("H 饮水"));
    let before = r.c.game.frame().world.inventory.clone();
    r.tap(Key::H)?;
    receipt(r, 4, 3, "已从水面饮水")?;
    ensure!(r.c.game.frame().world.inventory == before && body(r)?.needs.water >= 9998);

    aim(r, Gather::Berries)?;
    ensure!(r.frame()?.has("H 采野果"));
    r.tap(Key::H)?;
    receipt(r, 5, 4, "采得一份野果")?;
    let slots = &r.c.game.frame().world.inventory.slots;
    let berry = slots[3].as_ref().context("Missing berries")?;
    ensure!(berry.item_id == "exa:berries" && berry.quantity == 1 && berry.instance.is_none());
    expected[3] = Some(berry.clone());
    ensure!(slots == &expected && body(r)?.needs.forage_in > 0);
    let hud = r.frame()?;
    ensure!(
        hud.has("个人采果还需") && !hud.has("H 采野果"),
        "Missing harvest cooldown"
    );
    r.look(0., -0.1)?;
    Ok(())
}

fn rest(r: &mut Run) -> Result<()> {
    ensure!(r.frame()?.has("Z 短休"), "Missing rest shortcut");
    r.tap(Key::Z)?;
    receipt(r, 6, 4, "移动、攻击")?;
    ensure!(
        r.frame()?.has("Z 结束"),
        "Missing rest cancellation shortcut"
    );
    for (key, panel) in [(Key::Tab, Panel::Inventory), (Key::Escape, Panel::Pause)] {
        let first = body(r)?.needs.rest.context("Missing active rest")?;
        ensure!(first.action_id == 6);
        r.tap(key)?;
        r.tap(Key::Z)?;
        let end = Instant::now() + Duration::from_secs(4);
        loop {
            let view = r.frame()?;
            let owner = if panel == Panel::Pause {
                r.c.ui.menu.panel()
            } else {
                r.c.ui.world.ui.panel
            };
            ensure!(owner == panel && r.c.game.capture() == Capture::Free);
            let n = body(r)?.needs;
            let now = n.rest.context("Rest interrupted by menu")?;
            ensure!(n.request_id == 6 && now.action_id == first.action_id && Instant::now() < end);
            if now.remaining_seconds < first.remaining_seconds {
                let label = if panel == Panel::Pause {
                    "游戏菜单"
                } else {
                    "短休"
                };
                ensure!(view.has(label), "Missing visible {panel:?} overlay");
                break;
            }
        }
        if panel == Panel::Pause {
            r.command_key(Key::Escape, None)?;
            r.frame()?;
        } else {
            r.tap(key)?;
        }
        ensure!(
            r.c.ui.menu.panel() == Panel::None
                && r.c.ui.world.ui.panel == Panel::None
                && r.c.game.capture() == Capture::Free
        );
        r.capture()?;
    }
    r.tap(Key::Z)?;
    receipt(r, 7, 4, "已结束短休")?;
    ensure!(body(r)?.needs.rest.is_none());
    r.tap(Key::Z)?;
    receipt(r, 8, 4, "移动、攻击")?;
    ensure!(body(r)?.needs.rest.is_some_and(|v| v.action_id == 8));
    r.edge(Key::Space, Edge::Press);
    r.advance_input(1. / 30.)?;
    r.edge(Key::Space, Edge::Release);
    r.wait("Authoritative jump", |g| {
        !g.frame().world.authoritative_body().grounded
    })?;
    let n = body(r)?.needs;
    ensure!(n.request_id == 8 && n.rest.is_none() && n.fatigue >= 2);
    r.wait("Landing", |g| g.frame().world.authoritative_body().grounded)?;
    Ok(())
}

fn reopen(r: &mut Run, save: &Path) -> Result<()> {
    let before = r.c.game.frame();
    let (old, source) = (before.generation, before.frontier_source);
    let inventory = before.world.inventory.slots.clone();
    let id = generated_id(&read(&save.join("1.uuid"), 37)?)?;
    let effects = r.c.game.disconnect();
    r.c.apply(effects, &Forbidden);
    r.wait("Save supplies", |g| {
        let f = g.frame();
        f.flow == Flow::Home && !f.connected && !f.local_running && !f.shutdown_pending
    })?;
    ensure!(stop(save)? == id);
    let effects = r.c.game.start(&r.start, Mode::Survival)?;
    r.c.apply(effects, &Forbidden);
    r.enter(0)?;
    let f = r.c.game.frame();
    ensure!(f.generation > old && f.frontier_source != source);
    ensure!(f.world.inventory.slots == inventory && f.world.inventory.revision == 0);
    ensure!(generated_id(&read(&save.join("1.uuid"), 37)?)? == id);
    Ok(())
}

fn play(r: &mut Run, save: &Path) -> Result<()> {
    supplies(r)?;
    rest(r)?;
    reopen(r, save)?;
    let n = body(r)?.needs;
    ensure!(
        n.rest.is_none()
            && n.request_id == 0
            && n.claim_in > 0
            && n.forage_in > 0
            && n.fatigue >= 2
    );
    eprintln!(
        "Reopened first life: claim {} s, forage {} s, fatigue {}",
        n.claim_in, n.forage_in, n.fatigue
    );
    Ok(())
}

#[test]
#[ignore = "Requires a fresh EXA_NEEDS_RUN and exclusive local IPv4 TLS QUIC"]
fn natural_provisions() -> Result<()> {
    fresh_survival("m9p-world", "EXA_NEEDS_RUN", play)
}
