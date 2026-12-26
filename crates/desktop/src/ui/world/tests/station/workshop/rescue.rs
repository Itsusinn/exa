//! Death remains private. Only the bag and its eventual disappearance are shared.
use super::*;
use crate::ui::{tests::Forbidden, world::Request};
use exa_client_runtime::{input::Capture, settings::Mode};
use std::path::PathBuf;
use winit::event::{ElementState, MouseButton};

const ENTRY: &str = "ui::world::tests::station::workshop::rescue::rescue_participant";
const CREATE: &str = "创建下一代角色";
const PICKUP: &str = "G 拾取遗物包 · 4 格";

fn directory() -> Result<PathBuf> {
    Ok(pair::root().join(format!("m9j-world-{}", number("EXA_RESCUE_RUN")?)))
}

#[test]
#[ignore = "Requires a fresh EXA_RESCUE_RUN and an isolated standalone server"]
fn rescue_pair() -> Result<()> {
    pair::serve(directory()?, ENTRY, |live| {
        let mut ids = [0; 2];
        for (i, name) in pair::CLIENTS.into_iter().enumerate() {
            let dir = live.join(name);
            let _guard = pin(&dir)?;
            require(&dir, "finished")?;
            ids[i] = serde_json::from_slice::<u64>(&read(&dir.join("bag"), 32)?)?;
        }
        ensure!(ids[0] == 1 && ids[0] == ids[1], "Different bag IDs");
        Ok(())
    })
}

#[test]
#[ignore = "Only invoked by rescue_pair in an isolated child process"]
fn rescue_participant() -> Result<()> {
    pair::participate(directory()?, play)?;
    Ok(())
}

fn require(dir: &Path, phase: &str) -> Result<()> {
    ensure!(read(&dir.join(phase), 0)?.is_empty());
    Ok(())
}

fn signal(dir: &Path, phase: &str) -> Result<()> {
    fs::File::create_new(dir.join(phase))?;
    Ok(())
}

fn wait_for(r: &mut Run, other: &Path, phase: &str) -> Result<()> {
    let until = Instant::now() + Duration::from_secs(20);
    while !other.join(phase).try_exists()? {
        ensure!(Instant::now() < until, "Missing peer phase {phase}");
        r.frame()?;
    }
    require(other, phase)
}

fn inspect(r: &Run, dead: bool) -> Result<u64> {
    let m = r.c.game.frame().world;
    let s = m.survival.as_ref().context("Missing survival snapshot")?;
    ensure!(s.life.generation == 1 && s.life.died_at.is_some() == dead);
    ensure!(m.dead() == dead && s.death_cause.is_some() == dead);
    let [bag] = s.remains.as_slice() else {
        anyhow::bail!("Expected one public bag")
    };
    ensure!(bag.id == 1 && bag.stacks == 4 && (dead || bag.reachable));
    Ok(bag.id)
}

fn death(r: &mut Run) -> Result<()> {
    let layout = r.frame()?;
    let m = r.c.game.frame().world;
    ensure!(m.hp == 0 && m.inventory.is_empty() && r.c.game.capture() == Capture::Free);
    ensure!(r.c.ui.world.ui.panel == Panel::None && r.receipt(Channel::Page) == &Status::Idle);
    ensure!(
        layout.has("第 1 代结束 · 失温") && layout.hit(CREATE).is_some(),
        "Missing cause or successor button"
    );
    inspect(r, true)?;
    Ok(())
}

fn release_request(r: &mut Run) -> Result<Option<Request>> {
    r.button(MouseButton::Left, ElementState::Released);
    let c = &mut r.c;
    let (mut output, request) = c.ui.layout(&mut c.game, [1280, 800], 1.);
    output.full.textures_delta.clear();
    ensure!(!c.finish_ui(output, false, None, &Forbidden));
    Ok(request)
}

fn successor_ticket(r: &mut Run) -> Result<Request> {
    r.press_stable(CREATE, None)?;
    let Some(ticket @ Request::Hud(_)) = release_request(r)? else {
        anyhow::bail!("Missing successor ticket")
    };
    Ok(ticket)
}

fn reconnect(r: &mut Run) -> Result<()> {
    let old = successor_ticket(r)?;
    let f = r.c.game.frame();
    let (generation, source) = (
        f.generation,
        f.frontier_source.context("Missing old source")?,
    );
    let effects = r.c.game.disconnect();
    r.c.apply(effects, &Forbidden);
    r.wait("Transport drained", |g| {
        let f = g.frame();
        f.flow == Flow::Home && !f.connected && !f.shutdown_pending
    })?;
    let w = r.c.game.frame().world;
    ensure!(w.online().is_none() && w.survival.is_none() && w.ground_items().is_empty());
    let effects = r.c.game.start(&r.start, Mode::Multiplayer)?;
    r.c.apply(effects, &Forbidden);
    r.wait("Reconnect to dead profile", |g| {
        let f = g.frame();
        f.flow == Flow::World
            && f.connected
            && f.world.ready
            && f.world.terrain.blocks.len() == 392
            && f.generation > generation
            && f.frontier_source.is_some_and(|next| next != source)
    })?;
    death(r)?;
    let outcome = old.dispatch(&mut r.c.ui, &mut r.c.game);
    ensure!(matches!(
        outcome.dispatch,
        Some(Err(exa_client_runtime::CommandError::Stale))
    ));
    Ok(())
}

impl Run {
    pub(in super::super) fn confirm_successor(&mut self) -> Result<()> {
        let ticket = successor_ticket(self)?;
        self.c.dispatch_world(ticket, &Forbidden);
        // Keep the last dead snapshot for a second click before polling the transport.
        self.button(MouseButton::Left, ElementState::Pressed);
        ensure!(
            self.present()?.hit(CREATE).is_some(),
            "Missing disabled control"
        );
        ensure!(
            release_request(self)?.is_none(),
            "Duplicate successor ticket"
        );
        eprintln!("Second click produced no successor request");
        self.wait("Generation 2", |g| {
            let m = g.frame().world;
            m.survival.as_ref().is_some_and(|s| s.life.generation == 2)
                && m.online()
                    .is_some_and(|o| o.allows_input() && o.private().is_some())
        })?;
        self.allow_death = false;
        Ok(())
    }
}

fn owner(r: &mut Run, user: &Path, other: &Path) -> Result<()> {
    r.allow_death = true;
    let original = r.c.game.frame().world.inventory.clone();
    ensure!(
        original.slots.iter().flatten().count() == 4
            && original.slots[0].as_ref().unwrap().instance.is_some()
    );
    r.open_at(0., -0.1)?;
    r.click_request(Channel::Page, 1, "刷新首页", true)?;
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
            == 1
    );
    r.wait("Hypothermia", |g| g.frame().world.dead())?;
    death(r)?;
    serde_json::to_writer(fs::File::create_new(user.join("bag"))?, &inspect(r, true)?)?;
    signal(user, "dead")?;
    wait_for(r, other, "partial")?;
    r.tap(Key::G)?;
    death(r)?;
    reconnect(r)?;
    r.tap(Key::G)?;
    death(r)?;
    eprintln!("Death closed tracking, released capture and survived reconnect without automatic succession");
    r.confirm_successor()?;
    let m = r.c.game.frame().world;
    let s = m.survival.as_ref().unwrap();
    ensure!(s.death_cause.is_none() && s.life.died_at.is_none() && s.needs.request_id == 0);
    ensure!(s.remains.len() == 1 && s.remains[0].id == 1 && s.remains[0].reachable);
    ensure!(
        m.hp == 100 && m.inventory.revision == 0 && m.inventory.slots[1..] == original.slots[1..]
    );
    ensure!(
        m.inventory.slots[0] != original.slots[0]
            && m.inventory.slots[0].as_ref().unwrap().instance.is_some()
    );
    ensure!(m.online().unwrap().private().unwrap().tracking.request_id == 0);
    ensure!(r.c.game.capture() == Capture::Free && r.receipt(Channel::Page) == &Status::Idle);
    let mut expected = m.inventory.slots.clone();
    expected[3] = original.slots[0].clone();
    for (i, n) in [(1, 3), (2, 4), (8, 4)] {
        expected[i].as_mut().unwrap().quantity = n;
    }
    r.capture()?;
    ensure!(r.frame()?.has(PICKUP), "Missing successor pickup hint");
    r.tap(Key::G)?;
    r.wait("Successor picked up the balance", |g| {
        g.frame()
            .world
            .survival
            .as_ref()
            .is_some_and(|s| s.remains.is_empty())
    })?;
    wait_for(r, other, "empty")?;
    let ack = r.c.game.frame().world.last_ack();
    let revision = r.c.game.frame().world.inventory.revision;
    r.tap(Key::G)?;
    r.wait("Repeat pickup acknowledged", |g| {
        g.frame().world.last_ack() > ack
    })?;
    ensure!(r.c.game.frame().world.inventory.revision == revision);
    r.cooldown()?;
    let w = r.c.game.frame().world;
    ensure!(
        w.inventory.slots == expected
            && w.inventory.revision == revision
            && w.survival.as_ref().unwrap().life.generation == 2
    );
    ensure!(!r.frame()?.has(PICKUP), "Stale successor pickup hint");
    eprintln!("Generation 2 retrieved the original tool, three rations, four waters and four bandages in total");
    Ok(())
}

fn helper(r: &mut Run, user: &Path, other: &Path) -> Result<()> {
    let before = r.c.game.frame().world.inventory.clone();
    let mut expected = before.slots.clone();
    ensure!(expected.iter().all(Option::is_some) && expected[1].as_ref().unwrap().quantity == 63);
    expected[1].as_mut().unwrap().quantity += 1;
    r.capture()?;
    wait_for(r, other, "dead")?;
    r.wait("Public bag", |g| {
        g.frame()
            .world
            .survival
            .as_ref()
            .is_some_and(|s| !s.remains.is_empty())
    })?;
    let layout = r.frame()?;
    ensure!(
        layout.has(PICKUP) && layout.hit(CREATE).is_none(),
        "Missing public pickup hint or private UI leak"
    );
    let id = inspect(r, false)?;
    serde_json::to_writer(fs::File::create_new(user.join("bag"))?, &id)?;
    r.tap(Key::G)?;
    r.wait("One ration", |g| {
        g.frame().world.inventory.revision > before.revision
    })?;
    ensure!(r.c.game.frame().world.inventory.slots == expected && inspect(r, false)? == id);
    let full = r.c.game.frame().world.inventory.clone();
    r.cooldown()?;
    r.tap(Key::G)?;
    r.wait("Full inventory warning", |g| {
        g.frame().world.container_error.contains("背包已满")
    })?;
    ensure!(r.c.game.frame().world.inventory == full && inspect(r, false)? == id);
    signal(user, "partial")?;
    r.wait("Bag removed", |g| {
        g.frame()
            .world
            .survival
            .as_ref()
            .is_some_and(|s| s.remains.is_empty())
    })?;
    let w = r.c.game.frame().world;
    let s = w.survival.as_ref().unwrap();
    ensure!(s.life.generation == 1 && s.death_cause.is_none() && w.inventory.slots == expected);
    ensure!(!r.frame()?.has(PICKUP), "Stale public pickup hint");
    signal(user, "empty")?;
    eprintln!("One ration added, same four stacks after pickup, then no public bag");
    Ok(())
}

fn play(r: &mut Run, index: usize, user: &Path, other: &Path) -> Result<()> {
    r.wait("Both clients", |g| {
        let f = g.frame();
        let w = f.world;
        f.flow == Flow::World
            && f.connected
            && !f.local_running
            && w.ready
            && w.body.grounded
            && w.terrain.blocks.len() == 392
            && w.actors.iter().filter(|a| a.kind == 0).count() == 2
            && w.online()
                .is_some_and(|o| o.allows_input() && o.private().is_some())
    })?;
    if index == 0 {
        owner(r, user, other)?
    } else {
        helper(r, user, other)?
    }
    signal(user, "finished")?;
    wait_for(r, other, "finished")
}
