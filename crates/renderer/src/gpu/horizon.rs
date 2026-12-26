//! Full-volume forest and desert review using an isolated local sandbox and real GPU uploads.
mod climate;
mod diffuse;
mod editing;
mod images;
mod motion;
mod preferences;
mod quality;
mod sites;
mod vegetation;

use super::{probe, Camera, Controller, Projection, Renderer};
use crate::materials::Maps;
use crate::terrain::coverage;
use anyhow::{ensure, Context, Result};
use exa_client_runtime::{
    input::Mode,
    settings::{self, Startup},
    terrain::{Coverage, Report, Ticket},
    Command, Flow,
};
use std::{
    fs::File,
    io::Write,
    path::PathBuf,
    thread,
    time::{Duration, Instant},
};

const FOREST: [f32; 3] = [-191.5, 53., 0.5];
const DESERT: [f32; 3] = [192.5, 88., 16.5];

struct Trial {
    game: Controller,
    renderer: Renderer,
    reader: probe::Reader,
    out: PathBuf,
    log: File,
    images: File,
    start: Instant,
    index: u64,
    limit: Duration,
    installed: [usize; 2],
}

fn at(p: [f32; 3], target: [f32; 3]) -> bool {
    p.into_iter().zip(target).all(|(x, y)| (x - y).abs() < 0.1)
}

// Flight is session-local. The R7 forest checkpoint lands ten meters below the survey pose.
fn forest_landing(position: [f32; 3], grounded: bool, flying: bool) -> bool {
    grounded && !flying && at(position, [FOREST[0], 43.002, FOREST[2]])
}

#[test]
fn new_session_must_land_on_the_original_forest_column() {
    let ground = [-191.5, 43.002, 0.5];
    assert!(forest_landing(ground, true, false));
    assert!(!forest_landing(FOREST, true, false));
    assert!(!forest_landing(ground, false, false));
    assert!(!forest_landing(ground, true, true));
    assert!(!forest_landing([-192.5, 43.002, 0.5], true, false));
}

impl Trial {
    fn step(&mut self, phase: &str, dt: f32) -> Result<Option<Report>> {
        ensure!(
            self.start.elapsed() < self.limit,
            "Global timeout at {phase}"
        );
        let before = Instant::now();
        let _ = self.game.tick(dt);
        let f = self.game.frame();
        ensure!(!f.local_error, "Server error during {phase}");
        let world = f.world;
        let d = &world.distant;
        let center = d.center;
        let roots = d.roots.clone();
        let raw = d.raw_bytes();
        let pos = world.body.position;
        let authority = world.authoritative_body().position;
        let tick = world.online().and_then(|s| s.tick());
        let generation = f.generation;
        let epoch = d.epoch;
        ensure!(
            world.terrain.blocks.len() <= 392
                && raw <= 48 << 20
                && d.tiles.len() <= 1536
                && d.desired.len() <= 1024
                && d.dirty.len() <= 1536
        );
        let upload = Instant::now();
        let mesh = self.renderer.update(&mut self.game)?;
        let upload_us = upload.elapsed().as_micros();
        let total_us = before.elapsed().as_micros();
        self.index += 1;
        let work = mesh.work;
        ensure!(mesh.attempts <= 2 && work.in_flight <= 3 && work.ready <= 3);
        let far = mesh
            .changes
            .installed
            .iter()
            .filter(|t| matches!(t, Ticket::Far { .. }))
            .count();
        let near = mesh.changes.installed.len() - far;
        ensure!(far <= 1 && mesh.near_error.is_none() && mesh.far_error.is_none());
        self.installed[0] += near;
        self.installed[1] += far;
        if !mesh.changes.installed.is_empty() {
            self.renderer.queue.submit([]);
        }
        let Some(report) = mesh.coverage() else {
            return Ok(None);
        };
        ensure!(mesh
            .network
            .is_some_and(|n| n.session == generation && n.epoch == epoch));
        let r = &report;
        ensure!(
            r.nodes <= 1536
                && r.vertices <= 1536 * 24576
                && r.fallback_sections <= 96
                && r.fallback_vertices <= 300000
        );
        coverage::audit(&mesh, center, &roots, r)
            .with_context(|| format!("Frame {} phase {phase}", self.index))?;
        let sample = serde_json::json!({
            "phase":phase,"frame":self.index,"us":self.start.elapsed().as_micros(),
            "installed":[near,far],"released":mesh.changes.released.len(),
            "generation":generation,"epoch":epoch,"center":center,"position":pos,"raw":raw,
            "authority":authority,"tick":tick,
            "update_us":total_us,"upload_us":upload_us,"attempts":mesh.attempts,
            "near":r.near_current,"guard":r.guard_current,"roots":r.roots_covered,"columns":r.covered_columns,
            "want":r.wanted,"received":r.received,"uploaded":r.uploaded,"outdated":r.outdated,
            "nodes":r.nodes,"vertices":r.vertices,"fallback":r.fallback_sections,"expired":r.expired,
            "near_pending":work.near_pending,"far_pending":work.far_pending,"in_flight":work.in_flight,"ready":work.ready,
            "level":r.level.map(|l|format!("{l:?}"))
        });
        writeln!(self.log, "{sample}")?;
        Ok(Some(report))
    }

    fn wait(
        &mut self,
        phase: &str,
        seconds: u64,
        condition: impl Fn(&Controller, &Report) -> bool,
    ) -> Result<()> {
        let start = Instant::now();
        let mut covered = false;
        loop {
            if let Some(r) = self.step(phase, 0.)? {
                if phase == "forest"
                    && !covered
                    && r.roots_covered == 81
                    && self.game.frame().world.distant.center == [-12, 0]
                    && at(self.game.frame().world.body.position, FOREST)
                {
                    eprintln!("First coverage {phase} {:?} {r:?}", start.elapsed());
                    covered = true;
                }
                if condition(&self.game, &r) {
                    eprintln!("Settled {phase} {:?} {r:?}", start.elapsed());
                    return Ok(());
                }
            }
            ensure!(
                start.elapsed() < Duration::from_secs(seconds),
                "Timeout in {phase}"
            );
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

    fn teleport(&mut self, phase: &str, target: [f32; 3], rapid: bool) -> Result<()> {
        thread::sleep(Duration::from_millis(620));
        let old = self.game.frame().world.distant.epoch;
        let [x, y, z] = target;
        self.command(&format!("/tp {x} {y} {z}"))?;
        self.wait(
            phase,
            if rapid {
                15
            } else if phase == "forest" {
                160
            } else {
                60
            },
            |game, r| {
                let w = game.frame().world;
                w.distant.epoch > old
                    && w.flying
                    && at(w.body.position, target)
                    && (rapid
                        || if phase == "forest" {
                            r.level == Some(Coverage::Full)
                        } else {
                            guard(r)
                        })
            },
        )
    }

    fn login(&mut self) -> Result<()> {
        let _ = self.game.focus(true);
        let _ = self.game.menu_presented();
        let _ = self.game.menu_presented();
        self.wait("login", 45, |g, r| {
            g.frame().connected && g.frame().local_running && r.level.is_some()
        })
    }

    fn play(&mut self, start: &Startup) -> Result<()> {
        self.login()?;
        let generation = self.game.frame().generation;
        let source = self
            .game
            .frame()
            .frontier_source
            .context("No world source")?;
        let id = std::fs::read(self.out.join("client.uuid"))?;
        ensure!(id.len() == 37);
        self.command("/fly on")?;
        self.wait("flight", 10, |g, _| g.frame().world.flying)?;
        self.teleport("forest", FOREST, false)?;
        self.compare("forest", FOREST, false)?;
        self.compare("aerial", FOREST, true)?;
        self.cross()?;
        self.teleport("desert", DESERT, false)?;
        self.compare("desert", DESERT, false)?;
        for (phase, p) in [("return", FOREST), ("reverse", DESERT), ("final", FOREST)] {
            self.teleport(phase, p, true)?;
        }
        self.wait("recover", 60, |_, r| guard(r))?;
        self.stop(false)?;
        let _ = self.game.start(start, settings::Mode::Sandbox)?;
        self.wait("rejoin", 60, |g, r| {
            let f = g.frame();
            guard(r)
                && f.generation > generation
                && f.frontier_source.is_some_and(|new| new != source)
                && forest_landing(f.world.body.position, f.world.body.grounded, f.world.flying)
        })?;
        ensure!(std::fs::read(self.out.join("client.uuid"))? == id);
        self.photo("landing", self.game.camera().context("No landing camera")?)?;
        // Reuse the original survey pose only for a like-for-like projection comparison.
        self.compare("rejoin", FOREST, false)?;
        Ok(())
    }

    fn stop(&mut self, exit: bool) -> Result<()> {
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
            let mesh = self.renderer.update(&mut self.game)?;
            let empty = mesh.visible().next().is_none() && mesh.network.is_none();
            let f = self.game.frame();
            if f.flow == goal && !f.local_running && !f.connected && !f.shutdown_pending {
                ensure!(empty && self.renderer.terrain().residents() == 0 && !f.local_error);
                ensure!(self.renderer.active_horizon() == super::Horizon::Clear);
                ensure!(f.world.terrain.blocks.is_empty() && f.world.distant.tiles.is_empty());
                break;
            }
            ensure!(
                start.elapsed() < Duration::from_secs(30),
                "Server did not stop"
            );
            thread::sleep(Duration::from_millis(10));
        }
        let world = File::options()
            .write(true)
            .open(self.out.join("world.bin.lock"))?;
        let client = File::options()
            .write(true)
            .open(self.out.join("client.uuid.lock"))?;
        world.try_lock()?;
        client.try_lock()?;
        ensure!(self.out.join("world.bin").is_file());
        Ok(())
    }
}

fn guard(r: &Report) -> bool {
    matches!(r.level, Some(Coverage::Guard | Coverage::Full)) && r.fallback_sections == 0
}

#[test]
#[ignore = "Requires a private TLS sandbox and exclusive Vulkan device"]
fn streamed_horizon() -> Result<()> {
    sandbox("EXA_M10A_DIR", Trial::play)
}

fn sandbox(key: &str, play: impl FnOnce(&mut Trial, &Startup) -> Result<()>) -> Result<()> {
    sandbox_with(key, wgpu::Features::empty(), play)
}

fn sandbox_with(
    key: &str,
    features: wgpu::Features,
    play: impl FnOnce(&mut Trial, &Startup) -> Result<()>,
) -> Result<()> {
    run_sandbox(probe::open_with(key, "horizon", features)?, play)
}

fn run_sandbox(
    (mut renderer, out): (Renderer, PathBuf),
    play: impl FnOnce(&mut Trial, &Startup) -> Result<()>,
) -> Result<()> {
    ensure!(renderer.install_materials(&Maps::load()?)?);
    let start = Startup::resolve(["--singleplayer", "--fov", "72"], &out, Some(&out), |k| {
        (k == "EXA_SAVE_PATH").then(|| out.join("world.bin").into_os_string())
    })?;
    let (mut game, _) =
        Controller::open_with_launcher(&start, Mode::Virtual, exa_local_server::start)?;
    ensure!(game.set_identity_path(out.join("client.uuid")));
    let reader = probe::Reader::new(&renderer);
    let mut trial = Trial {
        game,
        renderer,
        reader,
        log: File::create_new(out.join("frames.jsonl"))?,
        images: File::create_new(out.join("views.txt"))?,
        out,
        start: Instant::now(),
        index: 0,
        limit: Duration::from_secs(360),
        installed: [0; 2],
    };
    let result = play(&mut trial, &start);
    let stopped = trial.stop(true);
    result?;
    stopped
}
