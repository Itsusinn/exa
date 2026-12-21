//! Race for one stone, prove concurrent independent work, then follow one successor.
pub(super) mod jobs;
pub(super) mod ledger;
mod life;

use super::*;
use crate::ui::tests::Forbidden;
use exa_native_client::{
    crafting::{Action, Event},
    input::Capture,
    settings::Mode,
    Command, CommandError, Controller,
};
use jobs::Task;
use ledger::Book;
use serde_json::{json, Value};
use std::path::PathBuf;
use warehouse::{aisle, ledger::bag};

const LIVE: &str = "ui::world::tests::station::workshop::bench::live_participant";
const REOPEN: &str = "ui::world::tests::station::workshop::bench::reopen_participant";

fn directory() -> Result<PathBuf> {
    Ok(pair::root().join(format!("m9m-world-{}", number("EXA_BENCH_RUN")?)))
}

fn report(stage: &str, index: usize) -> Result<Value> {
    Ok(serde_json::from_slice(&read(
        &directory()?.join(format!("{stage}-{}.json", index + 1)),
        16384,
    )?)?)
}

fn save(stage: &str, index: usize, data: &Value) -> Result<()> {
    let path = directory()?.join(format!("{stage}-{}.json", index + 1));
    serde_json::to_writer(fs::File::create_new(path)?, data)?;
    Ok(())
}

fn review(live: &Path) -> Result<()> {
    let mut winners = 0;
    for index in 0..2 {
        let settled = report("settled", index)?;
        winners += usize::from(settled["won"].as_bool().context("Missing winner flag")?);
        let end = report("live", index)?;
        ensure!(end["generation"] == 2 - index && end["bag"] == 1);
        if live.ends_with("reopen") {
            ensure!(report("reopen", index)? == end);
        }
    }
    ensure!(winners == 1, "Expected exactly one successful transfer");
    Ok(())
}

#[test]
#[ignore = "Requires a fresh EXA_BENCH_RUN checkpoint"]
fn bench_live() -> Result<()> {
    pair::serve(directory()?, LIVE, review)
}

#[test]
#[ignore = "Requires an audited bench_live world"]
fn bench_reopen() -> Result<()> {
    let dir = directory()?;
    let _root = pin(&pair::root())?;
    let _dir = pin(&dir)?;
    let live = dir.join("live");
    let _prior = pin(&live)?;
    review(&live)?;
    pair::serve_round(dir, REOPEN, review, true)
}

#[test]
#[ignore = "Child of bench_live"]
fn live_participant() -> Result<()> {
    pair::participate(directory()?, play)?;
    Ok(())
}

#[test]
#[ignore = "Child of bench_reopen"]
fn reopen_participant() -> Result<()> {
    pair::participate_round(directory()?, reopen, true)?;
    Ok(())
}

struct Bench<'a> {
    r: &'a mut Run,
    index: usize,
    user: &'a Path,
    other: &'a Path,
    chest: [i32; 3],
    book: Book,
}

fn peer(g: &Controller) -> Option<u32> {
    let w = g.frame().world;
    let mut peers = w
        .actors
        .iter()
        .filter(|a| a.kind == 0 && a.id != w.player_id);
    let id = peers.next()?.id;
    assert!(peers.next().is_none(), "Unexpected third client");
    Some(id)
}

impl<'a> Bench<'a> {
    fn join(
        r: &'a mut Run,
        index: usize,
        user: &'a Path,
        other: &'a Path,
        reopen: bool,
    ) -> Result<Self> {
        let dir = directory()?.join("initial");
        let _pin = pin(&dir)?;
        let data: Value = serde_json::from_slice(&read(&dir.join("fixture.json"), 4096)?)?;
        let chest = serde_json::from_value(data["chest"].clone())?;
        warehouse::ready(r)?;
        r.wait("Two crafters", |g| {
            peer(g).is_some() && g.craft_state().owner.is_some()
        })?;
        let book = if reopen {
            Book::reopen(report("live", index)?)?
        } else {
            let w = r.c.game.frame().world;
            let pos: [f32; 3] = serde_json::from_value(data["feet"][index].clone())?;
            ensure!(w.hp == if index == 0 { 2 } else { 100 });
            ensure!(pos
                .into_iter()
                .zip(w.body.position)
                .all(|(a, b)| (a - b).abs() < 0.05));
            Book::initial(data["initial"][index].clone())
        };
        let this = Self {
            r,
            index,
            user,
            other,
            chest,
            book,
        };
        this.clean()?;
        Ok(this)
    }

    fn maker(&self) -> bool {
        self.index == 0
    }

    fn sync(&self, stage: &str) -> Result<()> {
        pair::barrier(self.user, self.other, stage)
    }

    fn clean(&self) -> Result<()> {
        let v = self.r.c.game.craft_state();
        let o = v.owner.context("No crafting state")?;
        ensure!(
            o.request_id == 0
                && o.result.is_none()
                && o.active.is_none()
                && v.selection.is_none()
                && v.pending_id.is_none()
                && v.cancel.is_none()
                && v.event.is_none()
        );
        self.book.check(self.r)
    }

    fn open(&mut self) -> Result<()> {
        let r = &mut self.r;
        if r.c.ui.world.ui.panel == Panel::None {
            if r.c.game.capture() == Capture::Free {
                r.capture()?;
            }
            r.tap(Key::Tab)?;
            ensure!(
                r.c.ui.world.ui.panel == Panel::Inventory && r.frame()?.has("随身物品"),
                "Inventory not visible"
            );
            r.tap(Key::C)?;
        }
        ensure!(
            r.c.ui.world.ui.panel == Panel::Craft && r.frame()?.has("随身制作"),
            "Craft page not visible"
        );
        Ok(())
    }

    fn close(&mut self) -> Result<()> {
        self.r.tap(Key::Tab)?;
        ensure!(self.r.c.ui.world.ui.panel == Panel::None);
        Ok(())
    }

    fn chest(&mut self, empty: bool) -> Result<()> {
        let r = &mut self.r;
        if r.c.game.capture() == Capture::Free {
            r.capture()?;
        }
        r.aim_at(self.chest.map(|x| x as f32 + 0.5))?;
        r.tap(Key::E)?;
        r.wait("Stone chest", |g| {
            g.frame()
                .world
                .container
                .as_ref()
                .is_some_and(|s| s.position == self.chest)
        })?;
        r.frame()?;
        ensure!(r.c.ui.world.ui.panel == Panel::Chest);
        let c = r.c.game.frame().world.container.as_ref().unwrap();
        ensure!(c.revision == u64::from(empty) && c.items.len() == usize::from(!empty));
        if !empty {
            ensure!(
                c.items[0].item_id == "exa:stone"
                    && c.items[0].quantity == 1
                    && c.items[0].instance.is_none()
            );
        }
        Ok(())
    }

    fn contest(&mut self) -> Result<()> {
        self.chest(false)?;
        let first = std::env::var("EXA_CRAFT_FIRST").unwrap_or_default();
        ensure!(matches!(first.as_str(), "" | "1" | "2"));
        let early = first == (self.index + 1).to_string();
        let barrier = |stage| pair::barrier(self.user, self.other, stage);
        aisle::shift_click(self.r, self.chest, || {
            barrier("pressed")?;
            if !early && !first.is_empty() {
                barrier("order")?;
            }
            Ok(())
        })?;
        if early {
            barrier("order")?;
        }
        self.sync("sent")?;
        self.r.wait("Stone transfer", |g| {
            let w = g.frame().world;
            w.container
                .as_ref()
                .is_some_and(|c| c.revision == 1 && c.items.is_empty())
                && (w.inventory.revision != 0 || !w.container_error.is_empty())
        })?;
        let w = self.r.c.game.frame().world;
        self.book.won = w.inventory.revision == 1;
        if self.book.won {
            ensure!(w.container_error.is_empty());
            self.book.stone();
        } else {
            ensure!(
                w.container_error.contains("箱子内容已变化"),
                "Missing stale chest rejection"
            );
        }
        self.book.check(self.r)?;
        eprintln!(
            "Stone won {}, revision {}",
            self.book.won, self.book.revision
        );
        aisle::close(self.r)?;
        self.knife()?;
        self.sync("knife")?;
        self.book.check(self.r)
    }
}

fn play(r: &mut Run, index: usize, user: &Path, other: &Path) -> Result<()> {
    let mut b = Bench::join(r, index, user, other, false)?;
    b.profession(if b.maker() { 2 } else { 0 })?;
    b.contest()?;
    b.interrupt()?;
    b.parallel()?;
    b.succession()?;
    b.verify("live")
}
fn reopen(r: &mut Run, index: usize, user: &Path, other: &Path) -> Result<()> {
    Bench::join(r, index, user, other, true)?.verify("reopen")
}
