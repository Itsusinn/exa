//! Exercise first aid against actual enemy contact, without injecting health or wounds.
mod legacy;

use super::*;
use exa_native_client::input::Direction;

fn nearest(r: &Run) -> Result<([f32; 3], f32)> {
    let w = r.c.game.frame().world;
    let p = w.body.position;
    w.actors
        .iter()
        .filter(|a| a.kind == 1 && a.hp > 0)
        .map(|a| {
            let [x, y, z] = a.position;
            let delta = [x - p[0], y - p[1], z - p[2]];
            (delta, delta[0].hypot(delta[2]).hypot(delta[1]))
        })
        .min_by(|a, b| a.1.total_cmp(&b.1))
        .context("No enemy in the published scene")
}

fn encounter(r: &mut Run) -> Result<()> {
    ensure!(r.c.game.capture() == Capture::Captured);
    let hp = r.c.game.frame().world.hp;
    for i in 0..300 {
        let (delta, dist) = nearest(r)?;
        if i % 60 == 0 {
            eprintln!(
                "Approach {i}, feet {:?}, offset {delta:?}",
                r.c.game.frame().world.body.position
            );
        }
        if dist < 1.5 || r.c.game.frame().world.hp < hp {
            break;
        }
        r.look(delta[0].atan2(-delta[2]), 0.)?;
        r.edge(Key::W, Edge::Press);
        r.edge(Key::Space, Edge::Press);
        r.advance_input(1. / 30.)?;
        r.edge(Key::Space, Edge::Release);
        r.edge(Key::W, Edge::Release);
    }
    let end = Instant::now() + Duration::from_secs(5);
    while r.c.game.frame().world.hp == hp {
        ensure!(
            Instant::now() < end,
            "No contact at {:?}, nearest offset {:?}",
            r.c.game.frame().world.body.position,
            nearest(r)?.0
        );
        r.frame()?;
    }
    ensure!(r.frame()?.has("流血"), "Bleeding warning unavailable");
    eprintln!("Enemy contact, HP {}", r.c.game.frame().world.hp);
    Ok(())
}

fn withdraw(r: &mut Run) -> Result<()> {
    r.command_key(Key::Slash, Some("/"))?;
    r.frame()?;
    ensure!(r.c.ui.editing() && r.c.game.capture() == Capture::Free);
    r.command_key(Key::Other(0), Some("spawn"))?;
    ensure!(r.frame()?.has("/spawn"), "Missing return command draft");
    r.command_key(Key::Enter, None)?;
    r.frame()?;
    r.command_key(Key::Escape, None)?;
    r.frame()?;
    r.wait("Return to spawn with bleeding", |g| {
        let w = g.frame().world;
        w.authoritative_body().grounded
            && w.log.iter().any(|l| l.text.contains("已返回出生点"))
            && w.survival
                .as_ref()
                .is_some_and(|s| s.needs.near_spawn && s.needs.dressing.is_none())
    })?;
    let b = body(r)?;
    ensure!(
        b.needs.wounds[4].bleeding == 1
            && b.needs.wounds.iter().filter(|w| w.damage != 0).count() == 1
    );
    ensure!(r.c.ui.world.ui.panel == Panel::None && !r.c.ui.editing());
    Ok(())
}

fn bleeding(r: &Run, id: Option<u64>) -> Result<()> {
    let b = body(r)?;
    let w = b.needs.wounds[4];
    ensure!(w.damage == 16 && w.bleeding == 1 && !w.bandaged);
    ensure!(b.bandages == 4 && b.first_bandage == Some(8));
    ensure!(
        b.needs.dressing.map(|v| v.action_id) == id
            && r.c.game.frame().world.inventory.revision == 4
    );
    if let Some(v) = b.needs.dressing {
        ensure!(v.part as usize == 4 && (1..=90).contains(&v.remaining));
    }
    Ok(())
}

fn treatment(r: &mut Run) -> Result<()> {
    let mut expected = r.c.game.frame().world.inventory.slots.clone();
    r.tap(Key::Tab)?;
    click(r, "身体  B")?;
    ensure!(r.c.ui.world.ui.panel == Panel::Body);
    let view = r.frame()?;
    ensure!(
        view.above("HP ", "身体状况") && view.has("流血 · Tab") && view.has("优先使用随身第 9 格"),
        "Missing triage banner or bandage count"
    );
    for part in ["头部", "躯干", "左臂", "右臂", "左腿", "右腿"] {
        ensure!(view.hit(part).is_some(), "Incomplete body region");
    }
    click(r, "左腿    损伤 16 / 100\n流血 1 级")?;
    ensure!(body(r)?.selected as usize == 4);
    click(r, "包扎左腿  Enter")?;
    receipt(r, 9, 4, "原地包扎中")?;
    bleeding(r, Some(9))?;
    r.tap(Key::Enter)?;
    receipt(r, 10, 4, "已取消包扎")?;
    bleeding(r, None)?;
    ensure!(r.frame()?.has("已取消包扎"), "Missing cancellation");
    r.tap(Key::Enter)?;
    receipt(r, 11, 4, "原地包扎中")?;
    bleeding(r, Some(11))?;
    r.tap(Key::Tab)?;
    r.capture()?;
    r.edge(Key::Space, Edge::Press);
    r.advance_input(1. / 30.)?;
    r.edge(Key::Space, Edge::Release);
    r.wait("Jump interrupt", |g| {
        !g.frame().world.authoritative_body().grounded
    })?;
    r.wait("Land after interruption", |g| {
        g.frame().world.authoritative_body().grounded
    })?;
    bleeding(r, None)?;
    ensure!(
        body(r)?.needs.feedback.contains("移动"),
        "Incorrect interruption reason"
    );
    r.tap(Key::Tab)?;
    r.tap(Key::B)?;
    ensure!(
        r.frame()?.has("移动打断包扎"),
        "Missing interruption notice"
    );
    r.tap(Key::B)?;
    r.tap(Key::B)?;
    ensure!(body(r)?.selected as usize == 0);
    r.tap(Key::Arrow(Direction::Up))?;
    ensure!(body(r)?.selected as usize == 4);
    r.tap(Key::Arrow(Direction::Down))?;
    ensure!(body(r)?.selected as usize == 0);
    r.tap(Key::Arrow(Direction::Down))?;
    ensure!(body(r)?.selected as usize == 2);
    r.tap(Key::Arrow(Direction::Down))?;
    ensure!(body(r)?.selected as usize == 4);
    ensure!(r.c.game.frame().world.inventory.slots == expected);
    r.tap(Key::Enter)?;
    receipt(r, 12, 4, "原地包扎中")?;
    let mut progress = false;
    let end = Instant::now() + Duration::from_secs(5);
    while body(r)?.needs.dressing.is_some() {
        ensure!(Instant::now() < end, "Dressing did not complete");
        bleeding(r, Some(12))?;
        let view = r.frame()?;
        if body(r)?.needs.dressing.is_some_and(|d| d.remaining <= 85) {
            ensure!(
                view.has("正在包扎左腿") && view.has("取消包扎"),
                "Missing dressing progress"
            );
            progress = true;
        }
    }
    ensure!(progress);
    receipt(r, 12, 5, "已止血")?;
    expected[8].as_mut().unwrap().quantity -= 1;
    ensure!(
        r.c.game.frame().world.inventory.slots == expected && r.frame()?.has("已包扎"),
        "Unexpected treatment outcome"
    );
    let wound = body(r)?.needs.wounds[4];
    ensure!(wound.damage == 16 && wound.bandaged && wound.bleeding == 0);
    Ok(())
}

fn play(r: &mut Run, save: &Path) -> Result<()> {
    supplies(r)?;
    rest(r)?;
    ensure!(
        body(r)?.needs.thermal.temperature == 3680 && r.frame()?.has("36.80°C"),
        "Unsafe spawn temperature"
    );
    encounter(r)?;
    withdraw(r)?;
    treatment(r)?;
    r.tap(Key::Tab)?;
    r.capture()?;
    let hp = r.c.game.frame().world.hp;
    r.tap(Key::Z)?;
    receipt(r, 13, 5, "移动、攻击")?;
    r.wait("Partial wound healing", |g| {
        g.inventory()
            .and_then(|v| v.body())
            .is_some_and(|b| b.needs.wounds[4].damage == 12)
    })?;
    r.tap(Key::Z)?;
    receipt(r, 14, 5, "已结束短休")?;
    let healed = body(r)?.needs.wounds;
    ensure!(r.c.game.frame().world.hp == hp + 1 && healed[4].bandaged && healed[4].bleeding == 0);
    reopen(r, save)?;
    let b = body(r)?;
    ensure!(b.bandages == 3 && b.needs.dressing.is_none() && b.needs.rest.is_none());
    ensure!(
        b.needs.wounds == healed && b.needs.request_id == 0 && r.c.game.frame().world.hp == hp + 1
    );
    eprintln!(
        "Reopened: HP {}, leg damage 12, three bandages, no active treatment",
        hp + 1
    );
    Ok(())
}

#[test]
#[ignore = "Requires a fresh EXA_AID_RUN and exclusive local TLS QUIC"]
fn natural_first_aid() -> Result<()> {
    fresh_survival("m9r-world", "EXA_AID_RUN", play)
}
