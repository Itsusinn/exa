//! Continue a treated first life through combat death, a cold restart and a public pickup.
use super::*;
use crate::ui::world::Request;
use exa_client_runtime::CommandError;

fn private_request(r: &mut Run) -> Result<Request> {
    r.tap(Key::V)?;
    ensure!(r.c.ui.world.ui.panel == Panel::Frontier);
    r.press_stable("刷新首页", None)?;
    r.button(MouseButton::Left, ElementState::Released);
    let c = &mut r.c;
    let (mut out, request) = c.ui.layout(&mut c.game, [1280, 800], 1.);
    out.full.textures_delta.clear();
    ensure!(!c.finish_ui(out, false, None, &Forbidden));
    let Some(old @ Request::Frontier(_)) = request else {
        anyhow::bail!("Missing tracking ticket")
    };
    r.tap(Key::Escape)?;
    Ok(old)
}

fn end_life(r: &mut Run) -> Result<Request> {
    r.allow_death = true;
    r.capture()?;
    let old = private_request(r)?;
    r.capture()?;
    encounter(r)?;
    r.command_key(Key::Slash, Some("/"))?;
    r.frame()?;
    r.command_key(Key::Other(0), Some("unsent"))?;
    let layout = r.frame()?;
    ensure!(
        r.c.ui.editing() && layout.has("/unsent") && layout.has("流血"),
        "Missing live warning or draft"
    );
    r.wait("Fatal enemy contact", |g| g.frame().world.dead())?;
    Ok(old)
}

fn verify_death(r: &mut Run) -> Result<()> {
    let layout = r.frame()?;
    let w = r.c.game.frame().world;
    ensure!(w.dead() && w.hp == 0 && w.pending.is_empty() && w.inventory.is_empty());
    ensure!(
        r.c.ui.world.ui.panel == Panel::None
            && !r.c.ui.editing()
            && r.c.game.capture() == Capture::Free
    );
    let s = w.survival.as_ref().context("Missing fatal snapshot")?;
    ensure!(s.life.generation == 1 && s.life.died_at.is_some() && s.death_cause.is_some());
    let cuts = s.needs.wounds.iter().filter(|w| w.bleeding > 0).count();
    ensure!(cuts > 0 && s.remains.len() == 1 && s.remains[0].stacks == 5);
    let [x, y, z] = w.body.position;
    let (day, hour, minute) = s.life.died_at.unwrap().calendar();
    ensure!(
        layout.has("第 1 代结束 · 战斗") || layout.has("第 1 代结束 · 失血"),
        "Unexpected cause of death"
    );
    ensure!(
        layout.has(&format!(
            "第 {day} 天 {hour:02}:{minute:02}    X {x:.1}   Y {y:.1}   Z {z:.1}"
        )) && layout.has(&format!("流血 {cuts} 处"))
            && layout.hit("创建下一代角色").is_some(),
        "Missing final details"
    );
    ensure!(
        !layout.has("unsent")
            && !layout.has("HP ")
            && !layout.has("刷新首页")
            && layout.inventory_key(1, true).is_none(),
        "Leaked controls after death"
    );
    eprintln!(
        "Death at [{x}, {y}, {z}], cuts {cuts}, bag {}",
        s.remains[0].id
    );
    Ok(())
}

fn restart_dead(r: &mut Run, save: &Path) -> Result<[f32; 3]> {
    verify_death(r)?;
    let f = r.c.game.frame();
    let (generation, source) = (f.generation, f.frontier_source);
    let pos = f.world.body.position;
    let before = f.world.survival.clone().unwrap();
    let id = generated_id(&read(&save.join("1.uuid"), 37)?)?;
    let effects = r.c.game.disconnect();
    r.c.apply(effects, &Forbidden);
    r.wait("Stop dead profile", |g| {
        let f = g.frame();
        f.flow == Flow::Home && !f.connected && !f.shutdown_pending && !f.local_running
    })?;
    ensure!(stop(save)? == id);
    let effects = r.c.game.start(&r.start, Mode::Survival)?;
    r.c.apply(effects, &Forbidden);
    r.wait("Reopen dead profile", |g| {
        let f = g.frame();
        f.flow == Flow::World
            && f.connected
            && f.local_running
            && f.world.ready
            && f.world.terrain.blocks.len() == 392
            && f.generation > generation
            && f.frontier_source.is_some()
            && f.frontier_source != source
    })?;
    ensure!(generated_id(&read(&save.join("1.uuid"), 37)?)? == id);
    r.tap(Key::G)?;
    r.tap(Key::V)?;
    verify_death(r)?;
    let w = r.c.game.frame().world;
    let now = w.survival.as_ref().unwrap();
    ensure!(
        w.body.position == pos
            && now.life == before.life
            && now.death_cause == before.death_cause
            && now.remains == before.remains
    );
    let (a, b) = (&before.needs, &now.needs);
    ensure!(
        a.food == b.food
            && a.water == b.water
            && a.fatigue == b.fatigue
            && a.wounds == b.wounds
            && a.thermal.temperature == b.thermal.temperature
    );
    Ok(pos)
}

fn return_to_bag(r: &mut Run, target: [f32; 3]) -> Result<()> {
    let mut swings = 0;
    for i in 0..480 {
        let w = r.c.game.frame().world;
        let s = w.survival.as_ref().context("No living profile")?;
        ensure!(s.life.generation == 2 && s.remains.len() <= 1);
        if let Some(b) = s
            .remains
            .first()
            .filter(|b| b.reachable && w.authoritative_body().grounded)
        {
            ensure!(b.id == 1 && b.stacks == 5);
            let [x, y, z] = b.position;
            r.sight([x, y + 0.25, z])?;
            r.drain()?;
            if r.frame()?.has("G 拾取遗物包 · 5 格") {
                eprintln!("Reachable after {i} steps and {swings} attack inputs");
                return Ok(());
            }
            continue;
        }
        if let Ok(([x, y, z], d)) = nearest(r) {
            if d < 2.35 {
                r.look(x.atan2(-z), (y - 0.58).atan2(x.hypot(z)).clamp(-1.45, 1.45))?;
                r.edge(Key::F, Edge::Press);
                r.advance_input(1. / 30.)?;
                r.edge(Key::F, Edge::Release);
                swings += 1;
                continue;
            }
        }
        let [x, _, z] = w.body.position;
        r.look((target[0] - x).atan2(z - target[2]), 0.)?;
        r.edge(Key::W, Edge::Press);
        r.edge(Key::Space, Edge::Press);
        r.advance_input(1. / 30.)?;
        r.edge(Key::Space, Edge::Release);
        r.edge(Key::W, Edge::Release);
    }
    anyhow::bail!("Could not reach original bag at {target:?} after {swings} attacks")
}

fn succession(r: &mut Run, save: &Path) -> Result<()> {
    play(r, save)?;
    let first = r.c.game.frame().world.inventory.slots.clone();
    r.track_life()?;
    let old = end_life(r)?;
    let pos = restart_dead(r, save)?;
    r.confirm_successor()?;
    let w = r.c.game.frame().world;
    let s = w.survival.as_ref().unwrap();
    ensure!(
        s.life.died_at.is_none() && s.death_cause.is_none() && s.needs.thermal.temperature == 3680
    );
    ensure!(
        s.needs.claim_in > 0
            && s.needs.request_id == 0
            && s.needs.wounds.iter().all(|p| p.damage == 0)
    );
    ensure!(
        w.hp == 100 && w.inventory.revision == 0 && w.inventory.slots.iter().flatten().count() == 4
    );
    let second = w.inventory.slots[0].clone().context("No fresh tool")?;
    let starter = second.instance.context("Fresh tool lacks an instance")?;
    let original = first[0]
        .as_ref()
        .and_then(|v| v.instance)
        .context("Missing first tool")?;
    ensure!(starter.uuid != original.uuid && starter.durability == 60 && original.durability == 60);
    ensure!(r.c.game.capture() == Capture::Free);
    r.capture()?;
    r.frame()?;
    r.life.as_ref().unwrap().check_successor()?;
    r.tap(Key::V)?;
    ensure!(r.c.ui.world.ui.panel == Panel::Frontier);
    let result = old.dispatch(&mut r.c.ui, &mut r.c.game);
    ensure!(matches!(result.dispatch, Some(Err(CommandError::Stale))));
    ensure!(
        r.c.game
            .frame()
            .world
            .online()
            .unwrap()
            .private()
            .unwrap()
            .tracking
            .request_id
            == 0
    );
    r.tap(Key::Escape)?;
    r.capture()?;
    return_to_bag(r, pos)?;
    let inventory = &r.c.game.frame().world.inventory;
    let before = inventory.slots[0]
        .clone()
        .context("Missing tool before pickup")?;
    let worn = before
        .instance
        .context("Expected an instance after combat")?;
    let hits = inventory.revision;
    ensure!(
        worn.uuid == starter.uuid
            && u64::from(
                starter
                    .durability
                    .checked_sub(worn.durability)
                    .context("Durability increased")?
            ) == hits
    );
    eprintln!(
        "Successor tool before pickup: {} durability, {hits} hits",
        worn.durability
    );
    r.tap(Key::G)?;
    r.wait("Collect remains", |g| {
        g.frame()
            .world
            .survival
            .as_ref()
            .is_some_and(|s| s.remains.is_empty())
            && g.frame().world.inventory.revision > 0
    })?;
    let w = r.c.game.frame().world;
    ensure!(
        w.inventory.slots.iter().filter(|x| **x == first[0]).count() == 1
            && w.inventory.slots[0].as_ref() == Some(&before)
            && w.inventory.revision == hits + 1
    );
    let items = bag(&r.c.game);
    for (key, n) in [
        ("exa:crowbar", 2),
        ("exa:ration", 4),
        ("exa:drinking_water", 4),
        ("exa:berries", 1),
        ("exa:bandage", 5),
    ] {
        ensure!(items.get(key) == Some(&n), "Unexpected quantity of {key}");
    }
    ensure!(items.len() == 5);
    let collected = w.inventory.clone();
    let ack = w.last_ack();
    r.tap(Key::G)?;
    r.wait("Second pickup input", |g| g.frame().world.last_ack() > ack)?;
    r.drain()?;
    let w = r.c.game.frame().world;
    ensure!(w.inventory.slots == collected.slots && w.inventory.revision == collected.revision);
    ensure!(w.survival.as_ref().unwrap().remains.is_empty() && w.hp > 0);
    r.life.as_ref().unwrap().check_pickup()?;
    eprintln!(
        "Generation 2 survived with HP {}, original crowbar recovered once",
        w.hp
    );
    Ok(())
}

#[test]
#[ignore = "Requires a new EXA_LEGACY_RUN and exclusive local TLS QUIC"]
fn natural_succession() -> Result<()> {
    fresh_survival("m9s-world", "EXA_LEGACY_RUN", succession)
}
