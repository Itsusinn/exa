//! Rebuild the live terrain cache from the same stream and after a server restart.
use super::*;
use anyhow::Context;
use exa_client_runtime::{
    input::Mode,
    settings::{self, Startup},
    terrain::{Coverage, Report},
    Command, Flow,
};
use std::{
    fs::{self, File},
    io::Write,
    path::{Path, PathBuf},
    rc::{Rc, Weak},
    thread,
    time::{Duration, Instant},
};

mod ecology;
mod spawn;
mod streaming;
mod structures;
mod visit;

type Buffer = Rc<[Packed]>;

#[derive(Debug, PartialEq, Eq, PartialOrd, Ord)]
enum Key {
    Near([i32; 3]),
    Far(exa_protocol::DistantTileKey),
}

struct Mesh {
    vertices: Option<Box<[Packed]>>,
    split: u32,
    anchors: Groups,
}

type Snapshot = BTreeMap<Key, Mesh>;

struct Trial {
    game: Controller,
    terrain: Terrain<Buffer>,
    dir: PathBuf,
    log: File,
}

impl Trial {
    fn buffers(&self) -> Vec<Weak<[Packed]>> {
        self.terrain
            .resident
            .values()
            .filter_map(|p| p.buffer.as_ref().map(Rc::downgrade))
            .collect()
    }

    fn reset(&mut self) -> Result<()> {
        let buffers = self.buffers();
        ensure!(!buffers.is_empty());
        self.terrain.reset(&mut self.game);
        ensure!(self.terrain.residents() == 0 && self.terrain.visible.is_empty());
        ensure!(buffers.iter().all(|b| b.upgrade().is_none()));
        eprintln!("Reset released {} CPU buffers", buffers.len());
        Ok(())
    }

    fn reject_one_upload(&mut self) -> Result<()> {
        let start = Instant::now();
        loop {
            ensure!(
                start.elapsed() < Duration::from_secs(5),
                "No upload after reset"
            );
            let _ = self.game.tick(0.);
            let mut rejected = false;
            let result = self.terrain.update(&mut self.game, |vertices| {
                ensure!(!vertices.is_empty());
                rejected = true;
                anyhow::bail!("Injected upload failure")
            });
            if rejected {
                let Err(error) = result else {
                    anyhow::bail!("Upload failure ignored");
                };
                ensure!(error.to_string() == "Injected upload failure");
                ensure!(self.buffers().is_empty());
                eprintln!("Rejected first nonempty upload without installing a buffer");
                return Ok(());
            }
            let _ = result?;
            thread::sleep(Duration::from_millis(8));
        }
    }

    fn snapshot(&self) -> Result<Snapshot> {
        let mut data = BTreeMap::new();
        let mut vertices = 0;
        let mut near = 0;
        for &(ticket, show) in &self.terrain.visible {
            let packet = &self.terrain.resident[&ticket];
            let key = match ticket {
                Ticket::Near { origin, .. } => {
                    near += 1;
                    ensure!(show);
                    Key::Near(origin)
                }
                Ticket::Far { tile, .. } => Key::Far(tile),
            };
            ensure!(packet.count as usize == packet.buffer.as_ref().map_or(0, |b| b.len()));
            vertices += packet.count as usize;
            let mesh = Mesh {
                vertices: packet.buffer.as_deref().map(Box::from),
                split: packet.split,
                anchors: packet.anchors.clone(),
            };
            ensure!(data.insert(key, mesh).is_none());
        }
        ensure!(near == 392 && data.len() > near && vertices > 0);
        eprintln!(
            "Visible {} including {near} near, vertices {vertices}",
            data.len()
        );
        Ok(data)
    }

    fn compare(&self, baseline: &Snapshot) -> Result<()> {
        let current = self.snapshot()?;
        ensure!(baseline.keys().eq(current.keys()), "Different visible keys");
        for (key, old) in baseline {
            let new = &current[key];
            ensure!(
                old.vertices == new.vertices,
                "Packed vertices changed at {key:?}"
            );
            ensure!(
                old.split == new.split && old.anchors == new.anchors,
                "Material ranges or anchors changed at {key:?}"
            );
        }
        Ok(())
    }

    fn wait(
        &mut self,
        phase: &str,
        mut done: impl FnMut(&Controller, &Report) -> bool,
    ) -> Result<()> {
        let start = Instant::now();
        let mut times = Vec::new();
        let mut installed = [0; 2];
        loop {
            ensure!(
                start.elapsed() < Duration::from_secs(180),
                "Timeout in {phase}"
            );
            let _ = self.game.tick(0.);
            let f = self.game.frame();
            ensure!(!f.local_error && matches!(f.flow, Flow::Entering | Flow::World));
            let d = &f.world.distant;
            let (center, roots, epoch, session) =
                (d.center, d.roots.clone(), d.epoch, f.generation);
            ensure!(
                d.raw_bytes() <= 48 << 20
                    && d.tiles.len() <= 1536
                    && d.desired.len() <= 1024
                    && d.dirty.len() <= 1536
                    && f.world.terrain.blocks.len() <= 392
            );
            let before = Instant::now();
            let frame = self.terrain.update(&mut self.game, |v| Ok(Rc::from(v)))?;
            let elapsed = before.elapsed();
            times.push(elapsed);
            let far = frame
                .changes
                .installed
                .iter()
                .filter(|t| matches!(t, Ticket::Far { .. }))
                .count();
            let near = frame.changes.installed.len() - far;
            installed[0] += near;
            installed[1] += far;
            ensure!(
                far <= 1
                    && frame.attempts <= 2
                    && frame.work.in_flight <= 3
                    && frame.work.ready <= 3
            );
            if let Some(r) = frame.coverage() {
                ensure!(frame
                    .network
                    .is_some_and(|n| n.session == session && n.epoch == epoch));
                ensure!(
                    r.nodes <= 1536
                        && r.vertices <= 1536 * 24576
                        && r.fallback_sections <= 96
                        && r.fallback_vertices <= 300000
                );
                coverage::audit(&frame, center, &roots, &r)
                    .with_context(|| format!("Coverage in {phase}"))?;
                writeln!(
                    self.log,
                    "{phase},{},{session},{epoch},{near},{far},{},{},{},{},{},{},{},{}",
                    start.elapsed().as_micros(),
                    frame.changes.released.len(),
                    r.near_current,
                    r.roots_covered,
                    r.covered_columns,
                    r.received,
                    r.uploaded,
                    r.wanted,
                    elapsed.as_nanos()
                )?;
                if done(&self.game, &r) {
                    times.sort_unstable();
                    let n = times.len();
                    eprintln!(
                        "{phase}: {:?}, updates {n}, installed {installed:?}, roots {}, uploaded {}/{}, p50 {:?}, p95 {:?}, max {:?}",
                        start.elapsed(), r.roots_covered, r.uploaded, r.wanted,
                        times[n.div_ceil(2)-1], times[(95*n).div_ceil(100)-1], times[n-1]
                    );
                    return Ok(());
                }
            }
            thread::sleep(Duration::from_millis(8));
        }
    }

    fn command(&mut self, cmd: &str) -> Result<()> {
        let effect = self
            .game
            .dispatch(self.game.frame().scope, Command::Chat(cmd.into()));
        ensure!(effect.dispatch == Some(Ok(())), "Command rejected: {cmd}");
        Ok(())
    }

    fn stop(&mut self, exit: bool) -> Result<()> {
        let buffers = self.buffers();
        let goal = if exit {
            let _ = self.game.request_exit();
            Flow::Exited
        } else {
            let _ = self.game.disconnect();
            Flow::Home
        };
        let start = Instant::now();
        loop {
            let _ = self.game.tick(0.);
            let frame = self.terrain.update(&mut self.game, |v| Ok(Rc::from(v)))?;
            let empty = frame.network.is_none() && frame.visible().next().is_none();
            let f = self.game.frame();
            if f.flow == goal && !f.connected && !f.local_running && !f.shutdown_pending {
                ensure!(empty && !f.local_error && self.terrain.residents() == 0);
                ensure!(f.world.terrain.blocks.is_empty() && f.world.distant.tiles.is_empty());
                break;
            }
            ensure!(
                start.elapsed() < Duration::from_secs(45),
                "Shutdown timeout"
            );
            thread::sleep(Duration::from_millis(10));
        }
        ensure!(buffers.iter().all(|b| b.upgrade().is_none()));
        let world = File::open(self.dir.join("world.bin.lock"))?;
        let identity = File::open(self.dir.join("client.uuid.lock"))?;
        world.try_lock()?;
        identity.try_lock()?;
        ensure!(
            world.metadata()?.len() == 0
                && identity.metadata()?.len() == 0
                && self.dir.join("world.bin").is_file()
        );
        eprintln!("Shutdown {goal:?}, caches empty and locks released");
        Ok(())
    }

    fn play(&mut self, start: &Startup) -> Result<()> {
        let _ = self.game.focus(true);
        let _ = self.game.menu_presented();
        let _ = self.game.menu_presented();
        self.wait("login", |g, r| {
            g.frame().connected && g.frame().local_running && r.level.is_some()
        })?;
        let source = self
            .game
            .frame()
            .frontier_source
            .context("Missing source")?;
        let identity = fs::read(self.dir.join("client.uuid"))?;
        self.command("/fly on")?;
        self.wait("flight", |g, _| g.frame().world.flying)?;
        thread::sleep(Duration::from_millis(620));
        let old = self.game.frame().world.distant.epoch;
        self.command("/tp -191.5 53 0.5")?;
        self.wait("forest", |g, r| {
            let w = g.frame().world;
            w.distant.epoch > old
                && w.distant.center == [-12, 0]
                && w.flying
                && r.level == Some(Coverage::Full)
        })?;
        let world = self.game.frame().world;
        ensure!(world.authoritative_body().position == [-191.5, 53., 0.5]);
        let epoch = world.distant.epoch;
        let baseline = self.snapshot()?;
        self.reset()?;
        self.wait("partial", |_, r| {
            r.uploaded >= 16 && r.uploaded < r.wanted && r.near_current >= 16
        })?;
        self.reset()?;
        self.reject_one_upload()?;
        self.wait("rebuild", |_, r| r.level == Some(Coverage::Full))?;
        let f = self.game.frame();
        ensure!(f.frontier_source == Some(source) && f.world.distant.epoch == epoch);
        self.compare(&baseline)?;
        self.stop(false)?;
        let _ = self.game.start(start, settings::Mode::Sandbox)?;
        self.wait("rejoin", |g, r| {
            let w = g.frame().world;
            w.distant.center == [-12, 0]
                && !w.flying
                && w.body.grounded
                && r.level == Some(Coverage::Full)
        })?;
        let f = self.game.frame();
        ensure!(
            f.frontier_source.is_some_and(|s| s != source)
                && fs::read(self.dir.join("client.uuid"))? == identity
        );
        ensure!(f
            .world
            .body
            .position
            .into_iter()
            .zip([-191.5, 43.002, 0.5])
            .all(|(a, b)| (a - b).abs() < 0.1));
        self.compare(&baseline)
    }
}

#[test]
#[ignore = "Requires a fresh EXA_TERRAIN_RUN and exclusive loopback"]
fn streamed_rebuild() -> Result<()> {
    isolated(Trial::play)
}

fn isolated(play: impl FnOnce(&mut Trial, &Startup) -> Result<()>) -> Result<()> {
    run_isolated(false, play)
}

fn run_isolated(
    existing: bool,
    play: impl FnOnce(&mut Trial, &Startup) -> Result<()>,
) -> Result<()> {
    let raw = std::env::var("EXA_TERRAIN_RUN")?;
    let id = raw.parse::<i64>()?;
    ensure!(id > 0 && raw == id.to_string());
    let target = Path::new(env!("CARGO_MANIFEST_DIR"))
        .parent()
        .unwrap()
        .parent()
        .unwrap()
        .join("target");
    ensure!(fs::symlink_metadata(&target)?.is_dir());
    let dir = target.join(format!("r10-terrain-{id}"));
    if existing {
        ensure!(
            fs::symlink_metadata(&dir)?.is_dir()
                && fs::symlink_metadata(dir.join("world.bin"))?.is_file()
                && fs::symlink_metadata(dir.join("client.uuid"))?.is_file()
                && fs::symlink_metadata(dir.join("source"))?.is_dir()
                && fs::symlink_metadata(dir.join("source/world.bin"))?.is_file()
        );
    } else {
        fs::create_dir(&dir)?;
    }
    let start = Startup::resolve(["--singleplayer"], &dir, Some(&dir), |k| {
        (k == "EXA_SAVE_PATH").then(|| dir.join("world.bin").into_os_string())
    })?;
    let (mut game, _) =
        Controller::open_with_launcher(&start, Mode::Virtual, exa_local_server::start)?;
    ensure!(game.set_identity_path(dir.join("client.uuid")));
    let mut log = File::create_new(dir.join("frames.csv"))?;
    writeln!(
        log,
        "phase,us,session,epoch,near,far,released,current,roots,columns,received,uploaded,wanted,update_ns"
    )?;
    let mut trial = Trial {
        game,
        terrain: Terrain::default(),
        dir,
        log,
    };
    let result =
        std::panic::catch_unwind(std::panic::AssertUnwindSafe(|| play(&mut trial, &start)));
    let stopped = trial.stop(true);
    result.unwrap_or_else(|err| std::panic::resume_unwind(err))?;
    stopped
}
