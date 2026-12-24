//! Exercise the real sandbox and native input without a GPU or a desktop cursor.
use super::{Drops, Ground, Work, FIELD_SUPPLIES, MAX_ITEMS};
use anyhow::{ensure, Context, Result};
use exa_native_client::{
    controller::{Effects, Gesture},
    input::{Button, Capture, Edge, Event, Key, Mode},
    settings::{Mode as Launch, Startup},
    Controller, Flow, Frame,
};
use exa_protocol::ITEM_STACK_LIMIT;
use std::{
    fs,
    path::{Path, PathBuf},
    thread,
    time::{Duration, Instant},
};

fn directory() -> Result<PathBuf> {
    let raw = std::env::var("EXA_PICKUP_RUN")?;
    let id = raw.parse::<i64>()?;
    ensure!(id > 0 && raw == id.to_string());
    let root = Path::new(env!("CARGO_MANIFEST_DIR"))
        .parent()
        .unwrap()
        .join("target");
    let dir = root.join(format!("r10-continuous-{id}"));
    for path in [&root, &dir] {
        let metadata = fs::symlink_metadata(path)?;
        ensure!(metadata.is_dir());
        #[cfg(windows)]
        {
            use std::os::windows::fs::MetadataExt;
            ensure!(metadata.file_attributes() & 0x400 == 0);
        }
    }
    ensure!(fs::symlink_metadata(dir.join("world.bin"))?.is_file());
    ensure!(!dir.join("client.uuid").try_exists()?);
    fs::File::create_new(dir.join("started"))?;
    Ok(dir)
}

fn quiet(e: Effects<'_>) -> Result<()> {
    ensure!(e == Effects::default(), "Unexpected input effect");
    Ok(())
}

fn bag(f: &Frame<'_>, count: usize, revision: u64) -> Result<()> {
    let inventory = &f.world.inventory;
    ensure!(inventory.revision == revision && inventory.slots[1..].iter().all(Option::is_none));
    if count == 0 {
        ensure!(inventory.is_empty());
    } else {
        let slot = inventory.slots[0].as_ref().context("No supplies")?;
        ensure!(
            slot.quantity as usize == count
                && slot.item_id == FIELD_SUPPLIES
                && slot.instance.is_none()
        );
    }
    Ok(())
}

fn rows(f: &Frame<'_>, ground: &Ground, count: usize) -> Result<()> {
    let data = f.world.ground_items();
    ensure!(ground.len() == MAX_ITEMS - count && data.len() == ground.len());
    ensure!(ground.batches().count() == 1 && ground.singles().is_empty());
    let mut rendered = ground.ordered();
    for (i, row) in data.iter().enumerate() {
        ensure!(
            row.id as usize == i + count + 1
                && row.item_id == FIELD_SUPPLIES
                && row.instance.is_none()
                && row.position == data[0].position
        );
        let expected = Some((FIELD_SUPPLIES, row.into()));
        ensure!(rendered.next() == expected && ground.get(row.id) == expected);
    }
    ensure!(rendered.next().is_none());
    Ok(())
}

fn login(game: &mut Controller, ground: &mut Ground, count: usize) -> Result<u64> {
    let start = Instant::now();
    loop {
        quiet(game.tick(0.))?;
        let f = game.frame();
        ensure!(
            !f.local_error && start.elapsed() < Duration::from_secs(45),
            "Login failed"
        );
        let work = ground.update(&f);
        if ground.published() {
            ensure!(f.connected && f.local_running && f.flow == Flow::World);
            ensure!(work.built == MAX_ITEMS - count && game.capture() == Capture::Free);
            let elapsed = start.elapsed();
            bag(&f, count, 0)?;
            rows(&f, ground, count)?;
            ensure!(ground.candidates(&f).is_none());
            eprintln!("Published {} items in {elapsed:?}", ground.len());
            return f.frontier_source.context("Missing source");
        }
        // The entire baseline can arrive before the nearby terrain makes the world playable.
        ensure!(ground.is_empty() && !f.world.ready && f.flow == Flow::Entering);
        let state = f.world.online().and_then(|online| online.ground_state());
        let published = f.world.ground_items().len();
        ensure!(published == state.map_or(0, |s| s.total));
        ensure!(state.is_none() || published == MAX_ITEMS - count);
        thread::sleep(Duration::from_millis(2));
    }
}

fn collect(
    game: &mut Controller,
    ground: &mut Ground,
    count: usize,
    source: u64,
) -> Result<(Duration, Duration)> {
    let old = ground.revision();
    let start = Instant::now();
    for edge in [Edge::Press, Edge::Release] {
        quiet(game.event(
            Event::Key {
                physical: Key::G,
                logical: Key::G,
                edge,
                modifiers: Default::default(),
            },
            false,
        ))?;
    }
    quiet(game.tick(1. / 30.))?;
    ensure!(game.take_gesture() == Some(Gesture::Pickup));
    loop {
        let f = game.frame();
        ensure!(
            f.flow == Flow::World
                && f.frontier_source == Some(source)
                && f.connected
                && f.local_running
        );
        let projection = Instant::now();
        let work = ground.update(&f);
        let changes = ground.changes_since(Some(old));
        let duration = projection.elapsed();
        let elapsed = start.elapsed();
        ensure!(
            elapsed < Duration::from_secs(5),
            "No receipt for pickup {count}"
        );
        if ground.len() == MAX_ITEMS - count {
            let Drops::Patch([patch]) = changes.drops else {
                anyhow::bail!("Expected one patch")
            };
            ensure!(
                work == Work {
                    built: 0,
                    compared: 1,
                    removed: 1
                } && !changes.replace_remains
            );
            ensure!(
                patch.kind == FIELD_SUPPLIES
                    && patch.index == count - 1
                    && patch.len == ground.len()
            );
            ensure!(patch.write == Some((&f.world.ground_items()[ground.len() - count]).into()));
            ensure!(
                ground.get(count as u32).is_none()
                    && f.world.ground_items()[0].id as usize == count + 1
            );
            bag(&f, count, count as u64)?;
            return Ok((elapsed, duration));
        }
        ensure!(
            work == Work::default()
                && changes.drops == Drops::Keep
                && ground.len() == MAX_ITEMS - count + 1
        );
        bag(&f, count - 1, (count - 1) as u64)?;
        thread::sleep(Duration::from_millis(2));
        quiet(game.tick(0.))?;
    }
}

fn stop(game: &mut Controller, ground: &mut Ground, exit: bool) -> Result<()> {
    quiet(if exit {
        game.request_exit()
    } else {
        game.disconnect()
    })?;
    let start = Instant::now();
    loop {
        quiet(game.tick(0.))?;
        let f = game.frame();
        ground.update(&f);
        ensure!(
            !f.local_error && start.elapsed() < Duration::from_secs(45),
            "Shutdown failed"
        );
        if !f.connected && !f.local_running && !f.shutdown_pending {
            ensure!(f.flow == if exit { Flow::Exited } else { Flow::Home });
            ensure!(!ground.published() && ground.is_empty() && game.capture() == Capture::Free);
            return Ok(());
        }
        thread::sleep(Duration::from_millis(2));
    }
}

#[test]
#[ignore = "Fresh EXA_PICKUP_RUN sandbox from voxel::live::tests::continuous::seed"]
fn virtual_pickups() -> Result<()> {
    let dir = directory()?;
    let start = Startup::resolve(["--singleplayer"], &dir, Some(&dir), |key| {
        (key == "EXA_SAVE_PATH").then(|| dir.join("world.bin").into_os_string())
    })?;
    let (mut game, _) = Controller::open(&start, Mode::Virtual)?;
    let identity = dir.join("client.uuid");
    ensure!(game.set_identity_path(identity.clone()));
    let mut ground = Ground::default();
    quiet(game.focus(true))?;
    quiet(game.menu_presented())?;
    quiet(game.menu_presented())?;
    let result = (|| -> Result<()> {
        let mut source = login(&mut game, &mut ground, 0)?;
        let uuid = fs::read(&identity)?;
        for edge in [Edge::Press, Edge::Release] {
            quiet(game.event(Event::Button(Button::Left, edge), false))?;
        }
        ensure!(game.capture() == Capture::Captured);
        let total = ITEM_STACK_LIMIT as usize;
        let mut latency = Vec::new();
        let mut times = Vec::new();
        for count in 1..=total {
            let (elapsed, projection) = collect(&mut game, &mut ground, count, source)?;
            eprintln!("pickup={count} elapsed={elapsed:?} projection={projection:?}");
            latency.push(elapsed);
            times.push(projection);
        }
        rows(&game.frame(), &ground, total)?;
        for (label, values) in [("input_to_publication", latency), ("projection", times)] {
            let mut values = values;
            values.sort_unstable();
            eprintln!(
                "{label} n={total} p50={:?} p95={:?} max={:?}",
                values[total / 2 - 1],
                values[(total * 95).div_ceil(100) - 1],
                values[total - 1]
            );
        }
        for _ in 0..2 {
            stop(&mut game, &mut ground, false)?;
            quiet(game.start(&start, Launch::Sandbox)?)?;
            let next = login(&mut game, &mut ground, total)?;
            ensure!(source != next && fs::read(&identity)? == uuid);
            source = next;
        }
        Ok(())
    })();
    stop(&mut game, &mut ground, true)?;
    result
}
