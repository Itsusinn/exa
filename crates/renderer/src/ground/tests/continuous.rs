//! Exercise the real sandbox and native input without a GPU or a desktop cursor.
mod burst;
mod pair;
use super::{Drops, Ground, Work, FIELD_SUPPLIES, MAX_ITEMS};
use anyhow::{ensure, Context, Result};
use exa_client_runtime::{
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

fn location() -> Result<PathBuf> {
    let raw = std::env::var("EXA_PICKUP_RUN")?;
    let id = raw.parse::<i64>()?;
    ensure!(id > 0 && raw == id.to_string());
    let root = Path::new(env!("CARGO_MANIFEST_DIR"))
        .parent()
        .unwrap()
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
    Ok(dir)
}

fn directory() -> Result<PathBuf> {
    let dir = location()?;
    fs::File::create_new(dir.join("started"))?;
    Ok(dir)
}

fn quiet(e: Effects<'_>) -> Result<()> {
    ensure!(e == Effects::default(), "Unexpected input effect");
    Ok(())
}

#[derive(Clone, Copy)]
struct Scenario {
    mixed: bool,
}

impl Scenario {
    fn target(self, step: usize) -> usize {
        if self.mixed {
            1 + 1561 * step
        } else {
            step + 1
        }
    }

    fn keys(self) -> &'static [&'static str] {
        if self.mixed {
            &[FIELD_SUPPLIES, "exa:bandage", "exa:stone", "exa:plank"]
        } else {
            &[FIELD_SUPPLIES]
        }
    }

    fn bag(self, f: &Frame<'_>, count: usize, revision: u64) -> Result<()> {
        let inventory = &f.world.inventory;
        ensure!(inventory.revision == revision);
        let keys = self.keys();
        for (i, slot) in inventory.slots.iter().enumerate() {
            if i >= keys.len() || i >= count {
                ensure!(slot.is_none());
                continue;
            }
            let entry = slot.as_ref().context("Missing stack")?;
            ensure!(
                entry.item_id == keys[i]
                    && entry.instance.is_none()
                    && entry.quantity as usize == (count - i).div_ceil(keys.len())
            );
        }
        Ok(())
    }

    fn rows(self, f: &Frame<'_>, ground: &Ground, count: usize) -> Result<()> {
        let data = f.world.ground_items();
        ensure!(ground.len() == MAX_ITEMS - count && data.len() == ground.len());
        ensure!(ground.batches().count() == if self.mixed { 5 } else { 1 });
        ensure!(ground.singles().is_empty());
        let mut rendered = ground.ordered();
        let mut next = 0;
        let mut id = 1usize;
        for row in data {
            while next < count && id == self.target(next) {
                next += 1;
                id += 1;
            }
            let i = id - 1;
            let near =
                !self.mixed || (i.is_multiple_of(1561) && i / 1561 < ITEM_STACK_LIMIT as usize);
            let key = match (near, i % 8) {
                (false, 6) => "legacy:coil",
                (false, 7) => "legacy:nut",
                _ => self.keys()[i % self.keys().len()],
            };
            let position = if near {
                [28.5, 7., 32.5]
            } else {
                [
                    36. + (i % 200) as f32 * 0.125,
                    7. + (i % 4) as f32,
                    6. + (i / 200) as f32 * 0.0625,
                ]
            };
            ensure!(
                row.id as usize == id
                    && row.item_id == key
                    && row.instance.is_none()
                    && row.position == position,
                "Bad source row {id}"
            );
            let visual = if key.starts_with("legacy:") {
                "unknown"
            } else {
                key
            };
            let expected = Some((visual, row.into()));
            ensure!(rendered.next() == expected && ground.get(row.id) == expected);
            id += 1;
        }
        ensure!(next == count && id == MAX_ITEMS + 1 && rendered.next().is_none());
        Ok(())
    }

    fn login(self, game: &mut Controller, ground: &mut Ground, count: usize) -> Result<u64> {
        let start = Instant::now();
        loop {
            quiet(game.tick(0.))?;
            let f = game.frame();
            ensure!(
                !f.local_error && start.elapsed() < Duration::from_secs(45),
                "Login failed"
            );
            let work = ground.update(&f.render());
            if ground.published() {
                ensure!(f.connected && f.local_running && f.flow == Flow::World);
                ensure!(work.built == MAX_ITEMS - count && game.capture() == Capture::Free);
                let elapsed = start.elapsed();
                self.bag(&f, count, 0)?;
                self.rows(&f, ground, count)?;
                if self.mixed && count > 0 {
                    ensure!(ground
                        .candidates(&f.render())
                        .is_some_and(|items| items.is_empty()));
                } else {
                    ensure!(ground.candidates(&f.render()).is_none());
                }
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
        self,
        game: &mut Controller,
        ground: &mut Ground,
        count: usize,
        source: u64,
    ) -> Result<(Duration, Duration)> {
        let target = self.target(count - 1) as u32;
        let key = self.keys()[(count - 1) % self.keys().len()];
        let batch = ground
            .batches()
            .find(|b| b.kind == key)
            .context("Missing batch")?;
        let index = batch
            .instances
            .iter()
            .position(|row| row.id == target)
            .context("Missing drop")?;
        let len = batch.instances.len() - 1;
        let moved = (index != len).then_some(batch.instances[len]);
        let old = ground.revision();
        let start = Instant::now();
        press(game)?;
        loop {
            let f = game.frame();
            ensure!(
                f.flow == Flow::World
                    && f.frontier_source == Some(source)
                    && f.connected
                    && f.local_running
            );
            let projection = Instant::now();
            let work = ground.update(&f.render());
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
                ensure!(work.built == 0 && work.removed == 1 && !changes.replace_remains);
                ensure!(if self.mixed {
                    (1..=18).contains(&work.compared)
                } else {
                    work.compared == 1
                });
                ensure!(
                    patch.kind == key
                        && patch.index == index
                        && patch.len == len
                        && patch.write == moved
                );
                ensure!(
                    ground.get(target).is_none() && f.world.ground_items().len() == ground.len()
                );
                if !self.mixed {
                    ensure!(
                        index == count - 1 && f.world.ground_items()[0].id as usize == count + 1
                    );
                    ensure!(
                        patch.write == Some((&f.world.ground_items()[ground.len() - count]).into())
                    );
                }
                self.bag(&f, count, count as u64)?;
                return Ok((elapsed, duration));
            }
            ensure!(
                work == Work::default()
                    && changes.drops == Drops::Keep
                    && ground.len() == MAX_ITEMS - count + 1
            );
            self.bag(&f, count - 1, (count - 1) as u64)?;
            thread::sleep(Duration::from_millis(2));
            quiet(game.tick(0.))?;
        }
    }
}

fn press(game: &mut Controller) -> Result<()> {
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
    Ok(())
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
        ground.update(&f.render());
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

fn sequential(
    scenario: Scenario,
    game: &mut Controller,
    ground: &mut Ground,
    source: u64,
) -> Result<()> {
    let total = ITEM_STACK_LIMIT as usize;
    let mut latency = Vec::new();
    let mut times = Vec::new();
    for count in 1..=total {
        let (elapsed, projection) = scenario.collect(game, ground, count, source)?;
        eprintln!("pickup={count} elapsed={elapsed:?} projection={projection:?}");
        latency.push(elapsed);
        times.push(projection);
    }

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
    Ok(())
}

fn play(
    scenario: Scenario,
    workload: fn(Scenario, &mut Controller, &mut Ground, u64) -> Result<()>,
) -> Result<()> {
    let dir = directory()?;
    let start = Startup::resolve(["--singleplayer"], &dir, Some(&dir), |key| {
        (key == "EXA_SAVE_PATH").then(|| dir.join("world.bin").into_os_string())
    })?;
    let (mut game, _) =
        Controller::open_with_launcher(&start, Mode::Virtual, exa_local_server::start)?;
    let identity = dir.join("client.uuid");
    ensure!(game.set_identity_path(identity.clone()));
    let mut ground = Ground::default();
    quiet(game.focus(true))?;
    quiet(game.menu_presented())?;
    quiet(game.menu_presented())?;
    let result = (|| -> Result<()> {
        let mut source = scenario.login(&mut game, &mut ground, 0)?;
        let uuid = fs::read(&identity)?;
        for edge in [Edge::Press, Edge::Release] {
            quiet(game.event(Event::Button(Button::Left, edge), false))?;
        }
        ensure!(game.capture() == Capture::Captured);
        workload(scenario, &mut game, &mut ground, source)?;
        let total = ITEM_STACK_LIMIT as usize;
        scenario.rows(&game.frame(), &ground, total)?;
        for _ in 0..2 {
            stop(&mut game, &mut ground, false)?;
            quiet(game.start(&start, Launch::Sandbox)?)?;
            let next = scenario.login(&mut game, &mut ground, total)?;
            ensure!(source != next && fs::read(&identity)? == uuid);
            source = next;
        }
        Ok(())
    })();
    stop(&mut game, &mut ground, true)?;
    result
}

#[test]
#[ignore = "Fresh EXA_PICKUP_RUN sandbox from voxel::live::tests::continuous::seed"]
fn virtual_pickups() -> Result<()> {
    play(Scenario { mixed: false }, sequential)
}

#[test]
#[ignore = "Fresh EXA_PICKUP_RUN sandbox from voxel::live::tests::continuous::seed_mixed"]
fn virtual_pickups_mixed() -> Result<()> {
    play(Scenario { mixed: true }, sequential)
}
