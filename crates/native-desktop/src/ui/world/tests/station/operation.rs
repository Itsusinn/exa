//! M8j2 survival station operation. Use virtual input and run the original F1c audit separately after shutdown.
use super::{Flow, Forbidden, Mode, Run};
use crate::check::station::operation::record::{seconds, Balance, Book, NEEDS};
use anyhow::{ensure, Context, Result};
use copy::Copy as StationCopy;
use exa_native_client::{input::Key, inventory::Gather, utility::UtilityStatus, Controller};
use std::time::{Duration, Instant};

// Exclude only derived instruments. Keep every device field to avoid comparing rounded liters alone.
macro_rules! facts {
    ($g:expr) => {{
        let mut devices = $g
            .frame()
            .world
            .terrain
            .equipment
            .values()
            .cloned()
            .collect::<Vec<_>>();
        for d in &mut devices {
            d.reading = None;
        }
        devices.sort_by_key(|d| d.id);
        devices
    }};
}

mod copy;
mod input;
mod water;
mod window;

const NORTH: (f32, f32) = (30.5, 34.5);

impl Run {
    fn stable(&mut self, book: &mut Book, label: &str) -> Result<()> {
        let before = facts!(&self.c.game);
        let until = seconds(&self.c.game)? + 2;
        let end = Instant::now() + Duration::from_secs(12);
        loop {
            self.frame()?;
            ensure!(
                self.c.game.frame().connected
                    && Instant::now() < end
                    && facts!(&self.c.game) == before,
                "Devices changed or timeout during {label}"
            );
            if seconds(&self.c.game)? >= until {
                return book.mark(&self.c.game, label);
            }
        }
    }

    fn need(&mut self, key: Key, id: u64, rev: u64) -> Result<()> {
        let before = self.c.game.frame();
        let owner = (
            before.generation,
            before.frontier_source,
            before.world.player_id,
        );
        let old = &before
            .world
            .survival
            .as_ref()
            .context("Missing survival state")?
            .needs;
        ensure!(old.request_id + 1 == id && old.claim_in == 0);
        let water = old.water;
        self.tap(key)?;
        self.wait("Local survival receipt", |g| {
            g.frame()
                .world
                .survival
                .as_ref()
                .is_some_and(|s| s.needs.request_id >= id)
        })?;
        let f = self.c.game.frame();
        let n = &f
            .world
            .survival
            .as_ref()
            .context("Missing survival receipt")?
            .needs;
        ensure!(
            owner == (f.generation, f.frontier_source, f.world.player_id)
                && n.request_id == id
                && n.feedback.starts_with(NEEDS[id as usize - 1])
        );
        ensure!(f.world.inventory.revision == rev && (n.water > water) == (id < 3));
        ensure!(id != 2 || n.near_spawn);
        eprintln!("Local survival request #{id} {key:?} completed");
        Ok(())
    }

    fn drink(&mut self, book: &mut Book) -> Result<()> {
        let before = Balance::read(&self.c.game)?;
        self.travel(&[(32.5, 34.5), (32.5, 36.5)])?;
        self.inspect_device(8)?;
        // Single is disabled at the default amount. Set eleven before testing reset and increment by ten.
        for label in ["+10", "单份", "+10"] {
            self.click_device(8, label)?;
        }
        ensure!(Balance::read(&self.c.game)? == before);
        self.submit(8, "整批领取 11 份", 9)?;
        let after = Balance {
            stock: before.stock - 11,
            ..before
        };
        ensure!(Balance::read(&self.c.game)? == after);
        book.mark(&self.c.game, "collected")?;
        self.travel(&[])?;
        self.select_bar(0)?;
        self.wait("Natural thirst", |g| {
            g.frame()
                .world
                .survival
                .as_ref()
                .is_some_and(|s| s.needs.water < 9990)
        })?;
        self.need(Key::U, 1, 6)?;
        book.mark(&self.c.game, "U")?;
        self.travel(&[(32.5, 34.5), (25.5, 34.5), (25.5, 37.5)])?;
        self.aim_at([25.5, 48., 39.5])?;
        self.wait("Aim at water and become thirsty again", |g| {
            g.inventory().and_then(|v| v.gather_hint()) == Some(Gather::Drink)
                && g.frame()
                    .world
                    .survival
                    .as_ref()
                    .is_some_and(|s| s.needs.water < 9995)
        })?;
        book.mark(&self.c.game, "pond")?;
        let bag = self.c.game.frame().world.inventory.clone();
        self.need(Key::H, 2, 6)?;
        ensure!(self.c.game.frame().world.inventory == bag);
        book.mark(&self.c.game, "H")?;
        self.need(Key::K, 3, 7)?;
        ensure!(Balance::read(&self.c.game)? == after);
        book.mark(&self.c.game, "K")
    }

    fn reopen_station(&mut self, book: &mut Book, copy: &mut StationCopy) -> Result<()> {
        self.travel(&[(25.5, 34.5), (26., 35.)])?;
        self.select_bar(1)?;
        self.travel(&[(34.5, 35.), NORTH])?;
        book.mark(&self.c.game, "before-restart")?;
        let before = facts!(&self.c.game);
        let w = self.c.game.frame().world;
        let pos = w.authoritative_body().position;
        let mut bag = w.inventory.clone();
        bag.revision = 0;
        let effects = self.c.game.disconnect();
        self.c.apply(effects, &Forbidden);
        self.wait("First shutdown", |g| {
            let f = g.frame();
            f.flow == Flow::Home && !f.local_running && !f.connected && !f.shutdown_pending
        })?;
        copy.stopped()?;
        let effects = self.c.game.start(&self.start, Mode::Survival)?;
        self.c.apply(effects, &Forbidden);
        self.wait_station(15)?;
        self.wait("Power still disconnected after reopening", water::stopped)?;
        let w = self.c.game.frame().world;
        ensure!(
            w.inventory == bag
                && facts!(&self.c.game) == before
                && self.c.game.utility_status() == &UtilityStatus::Idle
        );
        ensure!(pos
            .into_iter()
            .zip(w.authoritative_body().position)
            .all(|(a, b)| (a - b).abs() < 0.01));
        self.stable(book, "reopened")?;
        self.inspect_device(15)?;
        ensure!(facts!(&self.c.game) == before && water::stopped(&self.c.game));
        book.mark(&self.c.game, "final")
    }

    fn operate(&mut self, book: &mut Book, copy: &mut StationCopy) -> Result<()> {
        self.enter(15)?;
        let [x, y, z] = self.c.game.frame().world.authoritative_body().position;
        ensure!((x - NORTH.0).hypot(z - NORTH.1) < 0.1 && (y - 48.).abs() < 0.01);
        ensure!(self.c.game.utility_status() == &UtilityStatus::Idle);
        book.mark(&self.c.game, "initial")?;
        self.supply(book)?;
        self.transfer(book)?;
        self.disconnect_wire(book)?;
        self.protect(book)?;
        self.drink(book)?;
        self.reopen_station(book, copy)
    }
}

#[test]
#[ignore = "Requires exclusive single-player TLS loopback, a stopped EXA_STATION_RUN and a fresh EXA_UTILITY_RUN"]
fn survival_station_operation() -> Result<()> {
    exercise(StationCopy::claim(copy::Source::Cpu)?)
}

#[test]
#[ignore = "Requires a verified native station report, exclusive TLS loopback and a fresh EXA_UTILITY_RUN"]
fn operate_window_checkpoint() -> Result<()> {
    exercise(StationCopy::claim(copy::Source::Window)?)
}

#[test]
#[ignore = "Requires a verified native station, fresh destination and exclusive single-player TLS loopback"]
fn operation_presentation_route() -> Result<()> {
    let mut copy = StationCopy::claim(copy::Source::Window)?;
    let file = std::fs::File::create_new(copy.root.join("started/timeline.jsonl"))?;
    let book = Book::new(file, copy.identity.clone());
    let result = crate::check::station::operation::online::exercise(
        &copy.root.clone(),
        &copy.save.clone(),
        book,
        || copy.stopped(),
    );
    let original = copy.unchanged();
    result?;
    original
}

fn exercise(mut copy: StationCopy) -> Result<()> {
    let file = std::fs::File::create_new(copy.root.join("started/timeline.jsonl"))?;
    let mut book = Book::new(file, copy.identity.clone());
    let mut run = match Run::open_paths(&copy.root, &copy.save) {
        Ok(r) => r,
        Err(first) => {
            if copy.unchanged().is_err() {
                eprintln!("Source verification failed after initialization error");
            }
            return Err(first);
        }
    };
    let mut first = std::panic::catch_unwind(std::panic::AssertUnwindSafe(|| {
        run.operate(&mut book, &mut copy)
    }))
    .unwrap_or_else(|_| Err(anyhow::anyhow!("Operation route aborted")))
    .err();
    drop(book);
    for (stage, result) in [
        ("Exit", run.quit()),
        ("Source verification", copy.unchanged()),
        ("Shutdown and both locks", copy.stopped()),
    ] {
        if let Err(error) = result {
            eprintln!("{stage} failed");
            first.get_or_insert(error);
        }
    }
    if let Some(error) = first {
        return Err(error);
    }
    eprintln!("Survival station operation complete: 25 stages, 9 device receipts, 3 survival receipts, stopped after reopening and released both locks");
    Ok(())
}
