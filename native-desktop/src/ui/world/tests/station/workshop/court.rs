//! Independent sandbox clients. Neither player nor the castle is preloaded.
mod encounter;
mod loot;
mod session;

use super::*;
use crate::ui::tests::Forbidden;
use exa_native_client::{audio::Footstep, input::Capture, settings::Mode};
use serde_json::{json, Value};
use std::path::PathBuf;
use warehouse::{aisle, ledger::bag};

const LIVE: &str = "ui::world::tests::station::workshop::court::live_participant";
const REOPEN: &str = "ui::world::tests::station::workshop::court::reopen_participant";
const GUARD: u32 = 0x817e780c;
const START: Point = [-370.5, 34., 201.5];
const WEST: Point = [-384.5, 34., 201.5];
const WALL: Point = [-387.5, 34., 201.5];
const DOOR: Point = [-383.5, 34., 201.5];
const AISLE: Point = [-383.5, 34., 198.5];
const SECOND: Point = [-383.5, 34., 199.9];
type Point = [f32; 3];

fn distance(a: Point, b: Point) -> f32 {
    (a[0] - b[0]).hypot(a[2] - b[2]).hypot(a[1] - b[1])
}

fn directory() -> Result<PathBuf> {
    Ok(pair::root().join(format!("m9l-world-{}", number("EXA_COURT_RUN")?)))
}

fn review(live: &Path) -> Result<()> {
    let dir = live.parent().context("No court directory")?;
    for role in [1, 2] {
        let load = |stage: &str| -> Result<Value> {
            let name = dir.join(format!("{stage}-{role}.json"));
            Ok(serde_json::from_slice(&read(&name, 4096)?)?)
        };
        let first = load("live")?;
        let next = load("reconnect")?;
        ensure!(first["player"] != next["player"] && first["peer"] != next["peer"]);
        ensure!(first["uuid"] == next["uuid"] && first["slots"] == next["slots"]);
        if live.ends_with("reopen") {
            let last = load("reopen")?;
            ensure!(last["uuid"] == first["uuid"] && last["slots"] == first["slots"]);
        }
    }
    Ok(())
}

#[test]
#[ignore = "Start two clients and a fresh sandbox under EXA_COURT_RUN"]
fn court_live() -> Result<()> {
    pair::serve_mode(directory()?, LIVE, review, false, true)
}

#[test]
#[ignore = "Requires a successful audited court_live run"]
fn court_reopen() -> Result<()> {
    let dir = directory()?;
    let _t = pin(&pair::root())?;
    let _d = pin(&dir)?;
    let prior = dir.join("live");
    let _p = pin(&prior)?;
    review(&prior)?;
    pair::serve_mode(dir, REOPEN, review, true, true)
}

#[test]
#[ignore = "Child of court_live"]
fn live_participant() -> Result<()> {
    pair::participate_mode(directory()?, play, false, true)?;
    Ok(())
}

#[test]
#[ignore = "Child of court_reopen"]
fn reopen_participant() -> Result<()> {
    pair::participate_mode(directory()?, reopen, true, true)?;
    Ok(())
}

struct Court<'a> {
    r: &'a mut Run,
    index: usize,
    user: &'a Path,
    other: &'a Path,
}

#[derive(Clone, Copy, Debug)]
struct Actor {
    id: u32,
    hp: i32,
    position: Point,
}

impl Court<'_> {
    fn hunter(&self) -> bool {
        self.index == 0
    }
    fn guard(&self) -> Option<Actor> {
        self.actor(true)
    }
    fn peer(&self) -> Option<Actor> {
        self.actor(false)
    }
    fn actor(&self, guard: bool) -> Option<Actor> {
        let w = self.r.c.game.frame().world;
        let mut rows = w.actors.iter().filter(|a| {
            if guard {
                a.kind == 1 && a.id == GUARD
            } else {
                a.kind == 0 && a.id != w.player_id
            }
        });
        let row = rows.next()?;
        assert!(rows.next().is_none(), "Duplicate guard or extra peer");
        Some(Actor {
            id: row.id,
            hp: row.hp,
            position: row.position,
        })
    }
    fn feet(&self) -> Point {
        self.r.c.game.frame().world.authoritative_body().position
    }
    fn alongside(&self, p: Point) -> bool {
        self.peer().is_some_and(|a| distance(a.position, p) < 0.28)
    }
    fn step(&self) -> Option<Footstep> {
        crate::sound::tests::footstep(&self.r.c.ui.sound, GUARD)
    }
    fn until(&mut self, label: &str, seconds: u64, ready: impl Fn(&Self) -> bool) -> Result<()> {
        let end = Instant::now() + Duration::from_secs(seconds);
        while !ready(self) {
            ensure!(
                Instant::now() < end,
                "Timeout at {label}, feet {:?}, guard {:?}, peer {:?}",
                self.feet(),
                self.guard(),
                self.peer()
            );
            self.r.frame()?;
        }
        Ok(())
    }
    fn watch(&mut self, ms: u64) -> Result<()> {
        let end = Instant::now() + Duration::from_millis(ms);
        while Instant::now() < end {
            self.r.frame()?;
        }
        Ok(())
    }
    fn sync(&mut self, label: &str) -> Result<()> {
        fs::File::create_new(self.user.join(label))?;
        let marker = self.other.join(label);
        self.until(label, 30, |_| marker.is_file())?;
        ensure!(read(&marker, 0)?.is_empty());
        Ok(())
    }
}

fn play(r: &mut Run, index: usize, user: &Path, other: &Path) -> Result<()> {
    r.mix_audio = true;
    let mut c = Court {
        r,
        index,
        user,
        other,
    };
    c.arrive("live")?;
    c.boundary()?;
    c.fight()?;
    c.loot()?;
    c.record("live")?;
    for turn in 0..2 {
        c.reconnect(turn)?;
    }
    c.record("reconnect")
}

fn reopen(r: &mut Run, index: usize, user: &Path, other: &Path) -> Result<()> {
    r.mix_audio = true;
    let mut c = Court {
        r,
        index,
        user,
        other,
    };
    c.arrive("reopen")?;
    c.record("reopen")
}
