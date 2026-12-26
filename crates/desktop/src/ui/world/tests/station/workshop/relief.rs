//! Reproduce the R7 resident route with two owners and a real public scene.
use super::{
    super::drive::{bag, change},
    *,
};
use crate::ui::{tests::Forbidden, world::Request};
use exa_client_runtime::{input::Capture, settings::Mode, CommandError};
use serde_json::{json, Value};
use winit::event::{ElementState, MouseButton};

const NPC: u32 = 0x8280_0800;

fn notice(r: &Run) -> Result<Value> {
    let w = r.c.game.frame().world;
    let o = w.online().context("Missing session")?;
    let rows = o.scene().context("Missing public scene")?.rows();
    let npc = rows.resident(NPC).context("Missing relief patrol")?;
    ensure!(npc.faction == 1 && rows.vehicle(1).is_some());
    let n = o
        .notices()
        .and_then(|n| n.get(NPC))
        .context("Missing public notice")?;
    ensure!(n.serial == 1 && n.created_at == 0 && n.id == NPC && n.next_supply == 3600);
    let mut v = serde_json::to_value(n)?;
    // Different clients need not be on the same tick. All other fields are shared.
    v.as_object_mut().unwrap().remove("tick");
    Ok(v)
}

fn both(visitor: &mut Run, driver: &mut Run, phase: &str) -> Result<u64> {
    visitor.frame()?;
    let a = notice(visitor)?;
    let end = Instant::now() + Duration::from_secs(3);
    loop {
        driver.frame()?;
        if notice(driver)? == a {
            break;
        }
        ensure!(Instant::now() < end, "Public notice diverged at {phase}");
    }
    let state = &a["state"][phase];
    let deadline = state[if phase == "Waiting" {
        "ready_at"
    } else {
        "deadline"
    }]
    .as_u64()
    .context("Wrong notice phase")?;
    let body = if phase == "Waiting" {
        json!({"ready_at":deadline})
    } else {
        json!({"quantity":2,"deadline":deadline})
    };
    ensure!(
        a == json!({"id":NPC,"serial":1,"created_at":0,"next_supply":3600,"state":{(phase):body}}),
        "Unexpected public fields at {phase}"
    );
    driver.verify_privacy()?;
    ensure!(
        driver.frame()?.has("河谷声望 0"),
        "Expected zero initial valley reputation"
    );
    eprintln!(
        "Both sessions saw {phase} until {deadline}, no holder identity or private rows disclosed"
    );
    Ok(deadline)
}

fn open(r: &mut Run, driver: bool) -> Result<()> {
    ensure!(r.c.game.capture() == Capture::Free);
    r.capture()?;
    if driver {
        r.look(std::f32::consts::FRAC_PI_2, -0.55)?;
    } else {
        r.look(0., 0.)?;
    }
    r.cooldown()?;
    ensure!(
        r.frame()?.has(if driver {
            "V 检查车辆"
        } else {
            "V 与居民交谈"
        }),
        "Missing target hint"
    );
    r.tap(Key::V)?;
    ensure!(r.c.game.capture() == Capture::Free && r.c.ui.world.ui.panel == Panel::Frontier);
    Ok(())
}

fn claim(visitor: &mut Run, driver: &mut Run) -> Result<()> {
    let resident = Channel::Resident;
    let original = visitor.c.game.frame().world.inventory.clone();
    ensure!(original.revision == 0);
    visitor.click_request(resident, 1, "与居民交谈", true)?;
    ensure!(both(visitor, driver, "Posted")? == 2700);
    visitor.click_request(resident, 2, "木板 × 3 换 绷带 × 1", false)?;
    ensure!(visitor.c.game.frame().world.inventory == original);
    ensure!(both(visitor, driver, "Posted")? == 2700);
    visitor.click_request(resident, 3, "接受委托", true)?;
    let until = both(visitor, driver, "Claimed")?;
    ensure!((14400..17100).contains(&until));
    visitor.click_request(Channel::Page, 1, "刷新首页", true)?;
    let ui = visitor.frame()?;
    ensure!(
        ui.has("共 1 项") && ui.has("饮用水 × 2") && ui.hit("交付物资").is_some(),
        "Delivery requirements or action missing"
    );
    ensure!(matches!(visitor.receipt(resident), Status::Completed(3, _)));
    let o = visitor.c.game.frame().world.online().unwrap();
    let p = o.private().unwrap();
    ensure!(p.tracking.total == 1 && p.tracking.request_id == 1 && p.scores.valley_aid == 0);
    ensure!(p
        .receipt
        .as_ref()
        .is_some_and(|r| r.request_id == 3 && r.success));
    let [row] = p.tracking.rows.as_slice() else {
        anyhow::bail!("Missing private claim")
    };
    ensure!(
        row.id == NPC
            && row.quantity == 2
            && row.deadline == until
            && row.serial == 1
            && row.generation == 1
    );
    ensure!(visitor.c.game.frame().world.inventory == original);
    let mut expected = bag(&visitor.c.game);
    change(&mut expected, "exa:drinking_water", -2)?;
    change(&mut expected, "exa:bandage", 2)?;
    visitor.click_request(resident, 4, "交付物资", true)?;
    let ready = both(visitor, driver, "Waiting")?;
    ensure!(ready >= until - 14400 + 900 && ready < 3600);
    let ui = visitor.frame()?;
    ensure!(
        ui.has("共 0 项") && ui.has("河谷声望 1") && ui.hit("交付物资").is_none(),
        "Completed delivery still actionable or reputation mismatch"
    );
    ensure!(matches!(
        visitor.receipt(Channel::Page),
        Status::Completed(1, _)
    ));
    let w = visitor.c.game.frame().world;
    let p = w.online().unwrap().private().unwrap();
    ensure!(
        p.tracking.total == 0
            && p.tracking.rows.is_empty()
            && p.scores.valley_aid == 1
            && p.scores.road_crew == 0
    );
    ensure!(w.inventory.revision == 1 && bag(&visitor.c.game) == expected);
    eprintln!("Rejected trade preserved revision 0, delivered two drinks and earned two bandages, reputation 1");
    visitor.c.focus(false, &Forbidden);
    visitor.frame()?;
    ensure!(
        visitor.c.ui.world.ui.panel == Panel::None && visitor.c.game.capture() == Capture::Free
    );
    visitor.c.focus(true, &Forbidden);
    visitor.frame()?;
    ensure!(visitor.c.game.capture() == Capture::Free);
    Ok(())
}

fn transfer(driver: &mut Run, board: bool) -> Result<()> {
    driver.cooldown()?;
    let label = if board { "上车" } else { "下车" };
    let id = if board { 2 } else { 3 };
    driver.choose(label, Some(1020.))?;
    let f = driver.c.game.frame();
    ensure!(f.seat_pending && driver.receipt(Channel::Vehicle) == &Status::Waiting(id));
    let pending = f.world.pending.len();
    driver.c.tick_world(0.1, &Forbidden);
    ensure!(driver.c.game.frame().world.pending.len() <= pending);
    driver.wait("Seat transfer", |g| !g.frame().seat_pending)?;
    let f = driver.c.game.frame();
    ensure!(matches!(driver.receipt(Channel::Vehicle),Status::Completed(n,_) if *n==id));
    ensure!(
        f.render_position == f.world.body.position,
        "Seat transition interpolated"
    );
    ensure!(
        f.world
            .online()
            .and_then(|o| o.scene())
            .and_then(|s| s.driven_by(f.world.player_id))
            .is_some()
            == board
    );
    Ok(())
}

fn drive(driver: &mut Run, visitor: &mut Run) -> Result<()> {
    let id = driver.c.game.frame().world.player_id;
    transfer(driver, true)?;
    visitor.wait("Remote driver", |g| {
        g.frame()
            .world
            .online()
            .and_then(|o| o.scene())
            .and_then(|s| s.driven_by(id))
            .is_some()
    })?;
    driver.tap(Key::Escape)?;
    driver.capture()?;
    ensure!(driver.frame()?.has("驾驶中"), "Driving indicator missing");
    let ack = driver.c.game.frame().world.last_ack();
    driver.forward(0., 14)?;
    for _ in 0..36 {
        driver.advance_input(1. / 30.)?;
        visitor.frame()?;
    }
    driver.drain()?;
    let w = driver.c.game.frame().world;
    let car = w
        .online()
        .and_then(|o| o.scene())
        .and_then(|s| s.driven_by(id))
        .context("Driver lost")?
        .0;
    let pos = car.anchor;
    ensure!(pos[2] < 16.3 && car.speed_mm_s == 0 && w.last_ack() > ack && w.pending.is_empty());
    visitor.wait("Observer convergence", |g| {
        g.frame()
            .world
            .online()
            .and_then(|o| o.scene())
            .and_then(|s| s.driven_by(id))
            .is_some_and(|(v, _)| v.anchor.iter().zip(pos).all(|(a, b)| (a - b).abs() < 0.01))
    })?;
    driver.tap(Key::V)?;
    transfer(driver, false)?;
    visitor.wait("Dismounted", |g| {
        g.frame()
            .world
            .online()
            .and_then(|o| o.scene())
            .and_then(|s| s.rows().vehicle(1))
            .is_some_and(|v| v.driver.is_none() && v.anchor == pos)
    })?;
    eprintln!("Both sessions observed player {id} park at {pos:?}, seat transitions completed");
    Ok(())
}

// Preserve a real, undispatched button across a disconnect and a new session.
fn reconnect(visitor: &mut Run, driver: &mut Run) -> Result<()> {
    // Regaining focus must not silently reactivate world input.
    visitor.tap(Key::V)?;
    ensure!(
        visitor.c.ui.world.ui.panel == Panel::None && visitor.c.game.capture() == Capture::Free
    );
    open(visitor, false)?;
    visitor.press_stable("刷新首页", None)?;
    visitor.button(MouseButton::Left, ElementState::Released);
    let c = &mut visitor.c;
    let (mut out, request) = c.ui.layout(&mut c.game, [1280, 800], 1.);
    out.full.textures_delta.clear();
    ensure!(!c.finish_ui(out, false, None, &Forbidden));
    let Some(old @ Request::Frontier(_)) = request else {
        anyhow::bail!("No retained page request")
    };
    let f = c.game.frame();
    let (generation, source) = (f.generation, f.frontier_source);
    let before = bag(&c.game);
    let effects = c.game.disconnect();
    c.apply(effects, &Forbidden);
    visitor.wait("Old transport drained", |g| {
        let f = g.frame();
        f.flow == Flow::Home && !f.connected && !f.shutdown_pending
    })?;
    let f = visitor.c.game.frame();
    ensure!(
        !f.world.ready
            && f.world.online().is_none()
            && f.world.ground_items().is_empty()
            && f.world.terrain.blocks.is_empty()
    );
    driver.wait("Visitor disconnected", |g| {
        g.frame()
            .world
            .actors
            .iter()
            .filter(|a| a.kind == 0)
            .count()
            == 1
    })?;
    let effects = visitor.c.game.start(&visitor.start, Mode::Multiplayer)?;
    visitor.c.apply(effects, &Forbidden);
    ready_pair(visitor, driver)?;
    let f = visitor.c.game.frame();
    ensure!(
        f.generation > generation && f.frontier_source.is_some() && f.frontier_source != source
    );
    ensure!(bag(&visitor.c.game) == before && f.world.inventory.revision == 0);
    open(visitor, false)?;
    let c = &mut visitor.c;
    let stale = old.dispatch(&mut c.ui, &mut c.game);
    ensure!(matches!(stale.dispatch, Some(Err(CommandError::Stale))));
    let ui = visitor.frame()?;
    let w = visitor.c.game.frame().world;
    let p = w.online().unwrap().private().unwrap();
    ensure!(
        ui.has("河谷声望 1")
            && p.scores.valley_aid == 1
            && p.tracking.total == 0
            && p.tracking.request_id == 0,
        "Saved delivery reputation or tracking mismatch"
    );
    ensure!(p.receipt.is_none() && p.vehicle_result.is_none() && p.selection.is_none());
    for channel in [Channel::Vehicle, Channel::Resident, Channel::Page] {
        ensure!(visitor.receipt(channel) == &Status::Idle);
    }
    eprintln!("New connection retained goods and reputation, old page ticket rejected with all channels idle");
    Ok(())
}

fn scenario(visitor: &mut Run, driver: &mut Run) -> Result<()> {
    ready_pair(visitor, driver)?;
    open(driver, true)?;
    open(visitor, false)?;
    driver.click_request(Channel::Vehicle, 1, "检查车辆", true)?;
    claim(visitor, driver)?;
    drive(driver, visitor)?;
    reconnect(visitor, driver)
}

#[test]
#[ignore = "Requires a fresh EXA_RELIEF_RUN and standalone debug server"]
fn native_relief() -> Result<()> {
    run_world("m9h-world", "EXA_RELIEF_RUN", scenario)
}
