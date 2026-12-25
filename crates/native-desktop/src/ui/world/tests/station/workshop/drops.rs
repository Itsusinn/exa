//! Two separate clients consume the production QUIC stream, including a new source on reconnect.
mod check;
use super::*;
use crate::{ground::GroundScene, ui::tests::Forbidden};
use exa_native_client::{
    input::{Capture, Edge},
    settings::Mode,
};
use exa_native_renderer::ground::{Drops, Work};
use pair::barrier;
use serde_json::Value;
use std::path::PathBuf;

const LIVE: &str = "ui::world::tests::station::workshop::drops::live_participant";
const REOPEN: &str = "ui::world::tests::station::workshop::drops::reopen_participant";

fn directory() -> Result<PathBuf> {
    Ok(pair::root().join(format!("m9t-world-{}", number("EXA_PICKUP_RUN")?)))
}

fn count() -> Result<usize> {
    match read(&directory()?.join("count"), 6)?.as_slice() {
        b"1026" => Ok(1026),
        b"100000" => Ok(100_000),
        _ => anyhow::bail!("Invalid item checkpoint"),
    }
}

fn review(dir: &Path) -> Result<()> {
    let mut tools = Vec::new();
    for user in pair::CLIENTS {
        let read_bag = |root: &Path| -> Result<Value> {
            Ok(serde_json::from_slice(&read(
                &root.join(user).join("after.json"),
                4096,
            )?)?)
        };
        let now = read_bag(dir)?;
        let tool = now[0][3].as_str().context("No starter instance")?;
        ensure!(!tools.iter().any(|v| v == tool));
        tools.push(tool.to_owned());
        if dir.ends_with("reopen") {
            ensure!(
                read_bag(&directory()?.join("live"))? == now,
                "Cold restart changed inventory"
            );
        }
    }
    Ok(())
}

#[test]
#[ignore = "Requires a new EXA_PICKUP_RUN fixture"]
fn drops_live() -> Result<()> {
    pair::serve(directory()?, LIVE, review)
}

#[test]
#[ignore = "Requires the audited live EXA_PICKUP_RUN"]
fn drops_reopen() -> Result<()> {
    let dir = directory()?;
    let _root = pin(&pair::root())?;
    let _dir = pin(&dir)?;
    let _live = pin(&dir.join("live"))?;
    review(&dir.join("live"))?;
    pair::serve_round(dir, REOPEN, review, true)
}

#[test]
#[ignore = "Child process of drops_live"]
fn live_participant() -> Result<()> {
    pair::participate(directory()?, play)?;
    Ok(())
}

#[test]
#[ignore = "Child process of drops_reopen"]
fn reopen_participant() -> Result<()> {
    pair::participate_round(directory()?, reopen, true)?;
    Ok(())
}

fn login(r: &mut Run, scene: &mut GroundScene, total: usize, removed: usize) -> Result<()> {
    let start = Instant::now();
    let n = total - removed;
    let mut published = false;
    loop {
        ensure!(
            start.elapsed() < Duration::from_secs(45),
            "Ground login timeout"
        );
        r.frame()?;
        let f = r.c.game.frame();
        let w = f.world;
        let work = scene.tick(&f.render(), Instant::now());
        ensure!(
            w.ground_items().is_empty() || w.ground_items().len() == n,
            "Partial item baseline"
        );
        if scene.projection().published() {
            ensure!(work.built == if published { 0 } else { n } && scene.projection().len() == n);
            published = true;
        } else {
            ensure!(!published && scene.projection().is_empty());
        }
        if f.connected
            && f.flow == Flow::World
            && w.ready
            && w.body.grounded
            && w.terrain.blocks.len() == 392
            && w.online().is_some_and(|o| o.allows_input())
        {
            ensure!(!f.local_running && r.c.game.capture() == Capture::Free && published);
            break;
        }
    }
    check::rows(r, scene, total, removed)?;
    ensure!(scene.tick(&r.c.game.frame().render(), Instant::now()) == Work::default());
    Ok(())
}

struct Visit<'a> {
    user: &'a Path,
    other: &'a Path,
    owner: bool,
    total: usize,
}

impl Visit<'_> {
    fn collect(&self, r: &mut Run, scene: &mut GroundScene, taken: usize) -> Result<()> {
        let previous = scene.projection().revision();
        let f = r.c.game.frame();
        let old_stamp = f.world.online().unwrap().ground_changed_at().unwrap();
        let picks = scene
            .projection()
            .candidates(&f.render())
            .context("Missing candidates")?;
        let left = if self.total == 1026 { 3 - taken } else { 1 };
        ensure!(picks.len() == if self.owner { left } else { 0 });
        for (i, candidate) in picks.iter().enumerate() {
            let (value, name) = check::expected(self.total, taken - 1 + i);
            ensure!(
                candidate.instance == value
                    && candidate.item_id == name
                    && !candidate.label.is_empty()
            );
        }
        barrier(self.user, self.other, &format!("input-{taken}"))?;
        if self.owner {
            r.edge(Key::G, Edge::Press);
            r.edge(Key::G, Edge::Release);
        }
        let start = Instant::now();
        let n = self.total - taken;
        loop {
            ensure!(
                start.elapsed() < Duration::from_secs(12),
                "Missing removal {taken}"
            );
            r.frame()?;
            let f = r.c.game.frame();
            let w = f.world;
            let changed = w
                .online()
                .context("Lost source")?
                .ground_changed_at()
                .context("Lost baseline")?;
            if changed == old_stamp {
                ensure!(
                    w.ground_items().len() == n + 1
                        && scene.tick(&f.render(), Instant::now()) == Work::default()
                );
                continue;
            }
            ensure!(
                changed > old_stamp
                    && w.ground_items().len() == n
                    && scene.projection().candidates(&f.render()).is_none()
            );
            let work = scene.tick(&f.render(), Instant::now());
            let g = scene.projection();
            let edit = g.changes_since(Some(previous));
            if n == 1024 {
                ensure!(
                    matches!(edit.drops, Drops::Replace) && work.built == 1024 && work.removed == 0
                );
            } else {
                let Drops::Patch([patch]) = edit.drops else {
                    anyhow::bail!("Expected one removal")
                };
                ensure!(work.built == 0 && work.removed == 1 && work.compared == 1);
                ensure!(patch.kind == "exa:bandage" && patch.index == 0);
                if n == 1025 {
                    ensure!(patch.write.is_none() && patch.len == 0);
                } else {
                    ensure!(
                        patch.write == Some(check::expected(self.total, 99_995).0)
                            && patch.len == 19_999
                    );
                }
            }
            for (i, candidate) in picks.iter().enumerate() {
                ensure!(g.disappeared(candidate) == Some(i == 0));
            }
            break;
        }
        check::rows(r, scene, self.total, taken)?;
        check::inventory(
            r,
            self.owner,
            taken,
            if self.owner { taken as u64 } else { 0 },
        )?;
        Ok(())
    }
}

fn removed(total: usize) -> usize {
    if total == 1026 {
        2
    } else {
        1
    }
}

fn play(r: &mut Run, index: usize, user: &Path, other: &Path) -> Result<()> {
    let total = count()?;
    let v = Visit {
        user,
        other,
        owner: index == 0,
        total,
    };
    let mut scene = GroundScene::new(&r.start, Instant::now());
    login(r, &mut scene, total, 0)?;
    let before = check::inventory(r, v.owner, 0, 0)?;
    let candidate = scene
        .projection()
        .candidates(&r.c.game.frame().render())
        .and_then(|mut c| c.pop());
    r.capture()?;
    let k = removed(total);
    for n in 1..=k {
        v.collect(r, &mut scene, n)?;
    }
    let after = check::inventory(r, v.owner, k, if v.owner { k as u64 } else { 0 })?;
    ensure!(after[0] == before[0] && (v.owner || after == before));
    barrier(user, other, "collected")?;
    let old = r.c.game.frame();
    let (generation, source) = (old.generation, old.frontier_source);
    let effects = r.c.game.disconnect();
    r.c.apply(effects, &Forbidden);
    r.wait("Drain ground connection", |g| {
        g.frame().flow == Flow::Home && !g.frame().connected && !g.frame().shutdown_pending
    })?;
    scene.tick(&r.c.game.frame().render(), Instant::now());
    ensure!(
        !scene.projection().published()
            && scene.projection().is_empty()
            && r.c.game.frame().world.ground_items().is_empty()
    );
    if let Some(c) = &candidate {
        ensure!(scene.projection().disappeared(c).is_none());
    }
    barrier(user, other, "disconnected")?;
    let effects = r.c.game.start(&r.start, Mode::Multiplayer)?;
    r.c.apply(effects, &Forbidden);
    login(r, &mut scene, total, k)?;
    let f = r.c.game.frame();
    ensure!(
        f.generation > generation && f.frontier_source.is_some() && f.frontier_source != source
    );
    if let Some(c) = &candidate {
        ensure!(scene.projection().disappeared(c).is_none());
    }
    ensure!(check::inventory(r, v.owner, k, 0)? == after);
    serde_json::to_writer(fs::File::create_new(user.join("after.json"))?, &after)?;
    barrier(user, other, "reconnected")
}

fn reopen(r: &mut Run, index: usize, user: &Path, other: &Path) -> Result<()> {
    let total = count()?;
    let mut scene = GroundScene::new(&r.start, Instant::now());
    login(r, &mut scene, total, removed(total))?;
    let after = check::inventory(r, index == 0, removed(total), 0)?;
    serde_json::to_writer(fs::File::create_new(user.join("after.json"))?, &after)?;
    barrier(user, other, "reopened")
}
