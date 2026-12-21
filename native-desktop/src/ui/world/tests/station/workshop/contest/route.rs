use super::{
    super::super::drive::{bag, change},
    *,
};
use exa_native_client::frontier::Selection;
use serde_json::json;
use winit::event::{ElementState, MouseButton};

// Neither peer polls its network queue between this barrier and the release.
fn barrier(user: &Path, other: &Path, phase: &str) -> Result<()> {
    fs::File::create_new(user.join(phase))?;
    let end = Instant::now() + Duration::from_secs(12);
    while !other.join(phase).try_exists()? {
        ensure!(Instant::now() < end, "Other client did not reach {phase}");
        thread::sleep(Duration::from_millis(4));
    }
    ensure!(read(&other.join(phase), 0)?.is_empty());
    Ok(())
}

fn cargo(r: &Run, full: bool) -> Result<()> {
    let w = r.c.game.frame().world;
    let o = w.online().context("Disconnected")?;
    let v = o
        .scene()
        .and_then(|s| s.rows().vehicle(1))
        .context("Missing car")?;
    let Some(Selection::Vehicle(c)) = &o.private().context("Missing private state")?.selection
    else {
        anyhow::bail!("Missing inspection")
    };
    ensure!(c.target == v.target && c.target.revision == if full { 6 } else { 7 });
    let slots = c.slots.as_ref().context("Missing cargo")?;
    ensure!(slots.len() == 9 && slots[..8].iter().all(Option::is_none));
    ensure!(
        slots[8]
            .as_ref()
            .map(|e| (e.item_id.as_str(), e.quantity, e.instance.is_none()))
            == full.then_some(("exa:plank", 1, true))
    );
    Ok(())
}

fn compete(r: &mut Run, user: &Path, other: &Path, load: bool) -> Result<bool> {
    let (id, label, phase) = if load {
        (2, "取出 × 1", "withdraw")
    } else {
        (4, "上车", "board")
    };
    r.cooldown()?;
    r.press_stable(label, Some(1020.))?;
    cargo(r, load)?;
    barrier(user, other, phase)?;
    r.button(MouseButton::Left, ElementState::Released);
    r.present()?;
    ensure!(
        r.receipt(Channel::Vehicle) == &Status::Waiting(id),
        "Request {id} not pending"
    );
    let w = r.c.game.frame().world;
    let request = w
        .online()
        .and_then(|o| o.transfer())
        .and_then(|t| t.pending())
        .context("Missing pending ticket")?;
    let action = if load {
        json!({"Operate":{"target":{"id":1,"revision":6},"inventory_revision":0,"operation":{"Withdraw":{"cargo_slot":8,"quantity":1,"target":null}}}})
    } else {
        json!({"Board":{"target":{"id":1,"revision":7}}})
    };
    ensure!(
        request.request_id == id && request.generation == 1 && request.player_id == w.player_id
    );
    ensure!(
        serde_json::to_value(request.action)? == action,
        "Wrong pending vehicle action"
    );
    eprintln!("Player {} submitted #{id} {action}", w.player_id);
    let until = Instant::now() + Duration::from_secs(4);
    let won = loop {
        r.frame()?;
        match r.receipt(Channel::Vehicle) {
            Status::Waiting(n) if *n == id && Instant::now() < until => continue,
            Status::Completed(n, _) if *n == id => break true,
            Status::Rejected(n, _) if *n == id => break false,
            _ => anyhow::bail!("Missing contest receipt #{id}"),
        }
    };
    let reply =
        r.c.game
            .frame()
            .world
            .online()
            .and_then(|o| o.private())
            .and_then(|p| p.vehicle_result.as_ref())
            .context("Missing private result")?;
    ensure!(
        reply.request_id == id
            && reply.success == won
            && reply.id == Some(1)
            && reply.revision == won.then_some(if load { 7 } else { 8 })
    );
    if !won {
        // A snapshot of the occupied seat can revoke the loser's inspection before dispatch.
        let expected = if load {
            reply.message == "车辆不可见或已变化，请重新检查。"
        } else {
            matches!(
                reply.message.as_str(),
                "车辆有人驾驶或尚未停稳。" | "请先检查这辆车。"
            )
        };
        ensure!(expected, "Unexpected rejection for #{id}");
    }
    eprintln!("Receipt #{id}, won {won}, revision {:?}", reply.revision);
    Ok(won)
}

pub(super) fn play(r: &mut Run, index: usize, user: &Path, other: &Path) -> Result<Report> {
    r.wait("Both clients", |g| {
        let f = g.frame();
        let w = f.world;
        f.flow == Flow::World
            && !f.local_running
            && f.connected
            && w.ready
            && w.body.grounded
            && w.terrain.blocks.len() == 392
            && w.actors.iter().filter(|a| a.kind == 0).count() == 2
            && w.online()
                .is_some_and(|o| o.allows_input() && o.private().is_some())
    })?;
    let w = r.c.game.frame().world;
    let player = w.player_id;
    let before = w.inventory.clone();
    let mut expected = bag(&r.c.game);
    ensure!(before.revision == 0 && !expected.contains_key("exa:plank"));
    let [x, y, z] = w.body.position;
    eprintln!("Player {player} standing at {:?}", w.body.position);
    ensure!(
        (x - (14.75 + 3.5 * index as f32)).abs() < 0.0001
            && (y - 7.).abs() < 0.004
            && (z - 16.5).abs() < 0.0001
    );
    r.open_at((16.5 - w.body.position[0]).atan2(0.), -0.55)?;
    r.click_request(Channel::Vehicle, 1, "检查车辆", true)?;
    cargo(r, true)?;
    r.choose("货箱 1/9", None)?;
    r.choose("货箱 9 · 木板 × 1", Some(1020.))?;
    let plank = compete(r, user, other, true)?;
    cargo(r, false)?;
    let inv = r.c.game.frame().world.inventory.clone();
    if plank {
        change(&mut expected, "exa:plank", 1)?;
    } else {
        ensure!(inv == before);
    }
    ensure!(inv.revision == u64::from(plank) && bag(&r.c.game) == expected);
    r.choose("返回货箱", None)?;
    r.choose("返回车辆", None)?;
    r.click_request(Channel::Vehicle, 3, "检查车辆", true)?;
    cargo(r, false)?;
    ensure!(r.frame()?.hit("货箱 0/9").is_some());
    eprintln!(
        "Reinspection #3 confirmed empty cargo, bag revision {}",
        inv.revision
    );

    let boarded = compete(r, user, other, false)?;
    let w = r.c.game.frame().world;
    let driver = w
        .online()
        .and_then(|o| o.scene())
        .and_then(|s| s.rows().vehicle(1))
        .and_then(|v| v.driver)
        .context("No driver")?
        .player_id;
    ensure!(boarded == (driver == player) && w.inventory == inv);
    barrier(user, other, "seated")?;
    if boarded {
        r.tap(Key::Escape)?;
        r.capture()?;
        let ack = r.c.game.frame().world.last_ack();
        r.forward(0., 14)?;
        for _ in 0..36 {
            r.advance_input(1. / 30.)?;
        }
        r.drain()?;
        let w = r.c.game.frame().world;
        ensure!(w.last_ack() > ack && w.pending.is_empty());
        eprintln!("Driver ACK {ack} -> {}, no pending movement", w.last_ack());
    }
    r.wait("Stationary driven car", |g| {
        g.frame()
            .world
            .online()
            .and_then(|o| o.scene())
            .and_then(|s| s.rows().vehicle(1))
            .is_some_and(|v| {
                v.driver.is_some_and(|d| d.player_id == driver)
                    && v.speed_mm_s == 0
                    && v.anchor[2] < 16.3
            })
    })?;
    let w = r.c.game.frame().world;
    let car = w
        .online()
        .unwrap()
        .scene()
        .unwrap()
        .rows()
        .vehicle(1)
        .unwrap();
    let parked = car.anchor;
    if boarded {
        ensure!((w.authoritative_body().position[2] - parked[2]).abs() < 0.01);
    }
    let revision = car.target.revision + 1;
    eprintln!("Saw driver {driver} stop at {parked:?}");
    barrier(user, other, "parked")?;
    if boarded {
        r.tap(Key::V)?;
        r.click_request(Channel::Vehicle, 5, "下车", true)?;
    }
    r.wait("Driver left", |g| {
        g.frame()
            .world
            .online()
            .and_then(|o| o.scene())
            .and_then(|s| s.rows().vehicle(1))
            .is_some_and(|v| {
                v.driver.is_none() && v.target.revision == revision && v.anchor == parked
            })
    })?;
    ensure!(r.c.game.frame().world.inventory == inv);
    barrier(user, other, "finished")?;
    Ok(Report {
        player,
        plank,
        boarded,
        driver,
        parked,
        revision,
    })
}
