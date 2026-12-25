//! Observe the same warehouse on a running server and after an independent restart.
use super::*;
use crate::ui::tests::Forbidden;
use exa_native_client::{input::Capture, settings::Mode};
use pair::barrier;
use serde_json::{json, Value};
use std::path::PathBuf;

pub(super) mod aisle;
pub(super) mod ledger;
use ledger::{bag, report, Stock};

const FIRST: &str = "ui::world::tests::station::workshop::warehouse::live_participant";
const NEXT: &str = "ui::world::tests::station::workshop::warehouse::reopen_participant";

fn directory() -> Result<PathBuf> {
    Ok(pair::root().join(format!("m9k-world-{}", number("EXA_WAREHOUSE_RUN")?)))
}

fn review(live: &Path) -> Result<()> {
    let root = live.parent().context("Missing round")?;
    let stock = Stock::read(root)?;
    let mut winners = 0;
    for index in 0..2 {
        let first = report(root, index, "live")?;
        ensure!(
            report(root, index, "reconnect")? == first,
            "Reconnect changed ledger"
        );
        if live.ends_with("reopen") {
            ensure!(
                report(root, index, "reopen")? == first,
                "Restart changed ledger"
            );
        }
        let winner = first["generation"] == 2;
        winners += usize::from(winner);
        stock.check(index, winner, &first)?;
    }
    ensure!(winners == 1, "Expected one warehouse winner");
    Ok(())
}

#[test]
#[ignore = "Requires a fresh EXA_WAREHOUSE_RUN"]
fn warehouse_live() -> Result<()> {
    pair::serve(directory()?, FIRST, review)
}

#[test]
#[ignore = "Requires the same audited live EXA_WAREHOUSE_RUN"]
fn warehouse_reopen() -> Result<()> {
    let dir = directory()?;
    let live = dir.join("live");
    let _root = pin(&pair::root())?;
    let _dir = pin(&dir)?;
    let _old = pin(&live)?;
    review(&live)?;
    pair::serve_round(dir, NEXT, review, true)
}

#[test]
#[ignore = "Child process of warehouse_live"]
fn live_participant() -> Result<()> {
    pair::participate(directory()?, play)?;
    Ok(())
}

#[test]
#[ignore = "Child process of warehouse_reopen"]
fn reopen_participant() -> Result<()> {
    pair::participate_round(directory()?, reopen, true)?;
    Ok(())
}

pub(super) fn ready(r: &mut Run) -> Result<()> {
    r.wait("Connected survivor", |g| {
        let f = g.frame();
        let w = f.world;
        f.flow == Flow::World
            && f.connected
            && !f.local_running
            && w.ready
            && w.body.grounded
            && w.terrain.blocks.len() == 392
            && w.online().is_some_and(|o| o.allows_input())
            && w.survival.is_some()
    })?;
    ensure!(r.c.game.capture() == Capture::Free);
    Ok(())
}

fn reconnect(r: &mut Run, user: &Path, other: &Path) -> Result<()> {
    let f = r.c.game.frame();
    let old = (
        f.generation,
        f.frontier_source.context("Missing old connection")?,
        f.world.player_id,
    );
    let e = r.c.game.disconnect();
    r.c.apply(e, &Forbidden);
    r.wait("Disconnect", |g| {
        let f = g.frame();
        f.flow == Flow::Home && !f.connected && !f.shutdown_pending
    })?;
    let w = r.c.game.frame().world;
    ensure!(w.survival.is_none() && w.container.is_none() && w.online().is_none());
    barrier(user, other, "disconnected")?;
    let e = r.c.game.start(&r.start, Mode::Multiplayer)?;
    r.c.apply(e, &Forbidden);
    ready(r)?;
    let f = r.c.game.frame();
    ensure!(
        f.generation > old.0
            && f.frontier_source.is_some_and(|v| v != old.1)
            && f.world.player_id != old.2
    );
    Ok(())
}

struct Peer<'a> {
    user: &'a Path,
    other: &'a Path,
    index: usize,
    stock: Stock,
}

impl Peer<'_> {
    fn verify(&self, r: &mut Run, winner: bool, stage: &str) -> Result<()> {
        barrier(self.user, self.other, &format!("{stage}-start"))?;
        if !winner {
            aisle::open(self, r, true)?;
            aisle::close(r)?;
        }
        let w = r.c.game.frame().world;
        let s = w.survival.as_ref().context("Missing survival")?;
        ensure!(
            s.death_cause.is_none()
                && !w.dead()
                && s.remains.is_empty()
                && (!winner || s.needs.near_spawn)
        );
        let record = json!({"generation":s.life.generation,"slots":bag(r)});
        self.stock.check(self.index, winner, &record)?;
        if stage != "live" {
            ensure!(
                report(&directory()?, self.index, "live")? == record,
                "Inventory changed across connections"
            );
        }
        if r.c.game.capture() == Capture::Free {
            r.capture()?;
        }
        r.tap(Key::Tab)?;
        ensure!(
            r.c.ui.world.ui.panel == Panel::Inventory && r.frame()?.has("随身物品"),
            "Inventory not visible"
        );
        r.tap(Key::Tab)?;
        ensure!(r.c.ui.world.ui.panel == Panel::None && r.c.game.capture() == Capture::Free);
        let path = directory()?.join(format!("{stage}-{}.json", self.index + 1));
        serde_json::to_writer(fs::File::create_new(path)?, &record)?;
        eprintln!(
            "Verified {stage}, winner {winner}, generation {}",
            record["generation"]
        );
        barrier(self.user, self.other, &format!("{stage}-recorded"))
    }
}

fn play(r: &mut Run, index: usize, user: &Path, other: &Path) -> Result<()> {
    let peer = Peer {
        user,
        other,
        index,
        stock: Stock::read(&directory()?)?,
    };
    ready(r)?;
    r.wait("Both players in aisle", |g| {
        g.frame()
            .world
            .actors
            .iter()
            .filter(|a| a.kind == 0)
            .count()
            == 2
    })?;
    let winner = aisle::compete(&peer, r)?;
    if winner {
        aisle::succeed(&peer, r)?;
    } else {
        aisle::rescue(&peer, r)?;
    }
    peer.verify(r, winner, "live")?;
    reconnect(r, user, other)?;
    peer.verify(r, winner, "reconnect")
}

fn reopen(r: &mut Run, index: usize, user: &Path, other: &Path) -> Result<()> {
    let dir = directory()?;
    let peer = Peer {
        user,
        other,
        index,
        stock: Stock::read(&dir)?,
    };
    ready(r)?;
    let winner = report(&dir, index, "live")?["generation"] == 2;
    peer.verify(r, winner, "reopen")
}
