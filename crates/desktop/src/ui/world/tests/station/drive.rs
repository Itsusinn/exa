//! Default-seed survival. No preloaded map, inventory injection or direct commands.
mod garage;
mod harvest;
mod parts;
mod practice;
mod provisions;

use super::{
    archive::{lock, pin, plain, read, uuid},
    fixture::number,
    peer::host::Host,
    plan::{HAMMER, IRON, PLANK, STONE},
    Forbidden, Run,
};
use anyhow::{ensure, Result};
use exa_client_runtime::{
    input::{Edge, Key},
    Controller, Flow,
};
use std::{
    collections::BTreeMap,
    fs,
    path::Path,
    time::{Duration, Instant},
};

pub(super) type Bag = BTreeMap<String, i32>;
const PINE: &str = "exa:pine_wood";
const FRAME: &str = "exa:vehicle/frame";
const AXLE: &str = "exa:vehicle/axle";
const SEAT: &str = "exa:vehicle/seat";

pub(super) fn bag(g: &Controller) -> Bag {
    let mut items = Bag::new();
    for s in g.frame().world.inventory.slots.iter().flatten() {
        *items.entry(s.item_id.clone()).or_default() += s.quantity as i32;
    }
    items
}

pub(super) fn change(b: &mut Bag, item: &str, n: i32) -> Result<()> {
    let count = b.get(item).copied().unwrap_or_default() + n;
    ensure!(count >= 0, "Insufficient {item}");
    if count == 0 {
        b.remove(item);
    } else {
        b.insert(item.to_owned(), count);
    }
    Ok(())
}

impl Run {
    fn prospect(&mut self) -> Result<()> {
        self.wait("Natural survival spawn", |g| {
            let f = g.frame();
            f.flow == Flow::World
                && f.connected
                && !f.local_running
                && f.world.ready
                && f.world.body.grounded
                && f.world.online().is_some_and(|o| {
                    o.allows_input()
                        && o.tick().is_some()
                        && o.private()
                            .is_some_and(|p| p.generation == 1 && p.player_id == f.world.player_id)
                })
                && g.craft_state().owner.is_some()
        })?;
        let start = self.c.game.frame().world.body.position;
        eprintln!("Natural spawn {start:?}");
        ensure!(
            bag(&self.c.game)
                == [
                    ("exa:crowbar".into(), 1),
                    ("exa:ration".into(), 2),
                    ("exa:drinking_water".into(), 2),
                    ("exa:bandage".into(), 2)
                ]
                .into(),
            "Unexpected first life inventory"
        );
        self.capture()?;
        self.harvest()?;
        self.make_parts()?;
        self.assemble_and_drive()
    }

    // Submit one input per step and let the independent server advance on its own clock.
    pub(super) fn advance_input(&mut self, seconds: f32) -> Result<()> {
        std::thread::sleep(Duration::from_millis(36));
        if self.life.is_some() {
            self.tick_scene(Instant::now(), seconds)?;
        } else {
            self.c.tick_world(seconds, &Forbidden);
            self.last = Instant::now();
        }
        self.present()?;
        Ok(())
    }

    pub(super) fn drain(&mut self) -> Result<()> {
        for _ in 0..60 {
            self.advance_input(0.)?;
            let w = self.c.game.frame().world;
            if w.pending.is_empty() {
                ensure!(w.last_ack() > 0 && !w.flying);
                return Ok(());
            }
        }
        anyhow::bail!("Pending inputs did not drain")
    }

    pub(super) fn forward(&mut self, yaw: f32, steps: usize) -> Result<()> {
        self.look(yaw, 0.)?;
        self.edge(Key::W, Edge::Press);
        for _ in 0..steps {
            self.advance_input(1. / 30.)?;
        }
        self.edge(Key::W, Edge::Release);
        self.drain()?;
        eprintln!(
            "Forward {steps} steps, feet {:?}",
            self.c.game.frame().world.authoritative_body().position
        );
        Ok(())
    }

    fn sight(&mut self, [x, y, z]: [f32; 3]) -> Result<()> {
        let [px, py, pz] = self.c.game.frame().world.body.position;
        let (dx, dz) = (x - px, z - pz);
        self.look(
            dx.atan2(-dz),
            (y - py - 1.58).atan2(dx.hypot(dz)).clamp(-1.45, 1.45),
        )
    }
}

fn stop(save: &Path) -> Result<Vec<u8>> {
    let _world = lock(&save.join("world3d.bin.lock"))?;
    let _account = lock(&save.join("1.uuid.lock"))?;
    ensure!(read(&save.join("world3d.bin"), 1 << 20)?.starts_with(b"DNG3D001"));
    generated_id(&read(&save.join("1.uuid"), 37)?)
}

fn fresh_survival(prefix: &str, key: &str, play: fn(&mut Run, &Path) -> Result<()>) -> Result<()> {
    let target = Path::new(env!("CARGO_MANIFEST_DIR"))
        .parent()
        .unwrap()
        .parent()
        .unwrap()
        .join("target");
    let _target = pin(&target)?;
    let dir = target.join(format!("{prefix}-{}", number(key)?));
    fs::create_dir(&dir)?;
    let _dir = pin(&dir)?;
    let save = dir.join("survival");
    fs::create_dir(&save)?;
    let _save = pin(&save)?;
    let mut r = Run::open_paths(&dir, &save)?;
    let route = play(&mut r, &save);
    let exit = r.quit();
    let stopped = stop(&save);
    route.and(exit).and(stopped.map(|_| ()))
}

// A generated identity uses writeln!, unlike the 36-byte imported fixtures.
fn generated_id(bytes: &[u8]) -> Result<Vec<u8>> {
    if let Some(id) = bytes.strip_suffix(b"\n").filter(|id| uuid(id)) {
        return Ok(id.to_vec());
    }
    anyhow::bail!("Invalid generated identity format")
}

#[test]
fn only_a_canonical_id_with_one_line_feed_is_generated() -> Result<()> {
    let id = b"01234567-89ab-4cde-8fab-0123456789ab";
    ensure!(generated_id(id).is_err());
    let line = [id.as_slice(), b"\n"].concat();
    ensure!(generated_id(&line)? == id);
    ensure!(generated_id(&[line.as_slice(), b"\n"].concat()).is_err());
    ensure!(generated_id(&[id.as_slice(), b"\r\n"].concat()).is_err());
    ensure!(generated_id(b"\n").is_err());
    Ok(())
}

#[test]
#[ignore = "Requires a fresh EXA_DRIVE_RUN and a prebuilt independent debug server"]
fn survival_drive() -> Result<()> {
    let root = Path::new(env!("CARGO_MANIFEST_DIR"))
        .parent()
        .unwrap()
        .parent()
        .unwrap()
        .join("target");
    let _target = pin(&root)?;
    let _debug = pin(&root.join("debug"))?;
    let server = root
        .join("debug")
        .join(format!("exa-server{}", std::env::consts::EXE_SUFFIX));
    let _binary = plain(&server, false)?;
    let dir = root.join(format!("m9e-world-{}", number("EXA_DRIVE_RUN")?));
    fs::create_dir(&dir)?;
    let _dir = pin(&dir)?;
    let world = dir.join("world.bin");
    let identity = dir.join("identity");
    let mut host = Host::start(&server, &dir, &world)?;
    let result = (|| -> Result<()> {
        let mut r = host.connect(&dir, "Prospector", identity.clone())?;
        let route = r.prospect();
        let exit = r.quit();
        route.and(exit)
    })();
    let stop = host.stop();
    let cleanup = (|| -> Result<()> {
        let _save = lock(&dir.join("world.bin.lock"))?;
        let _user = lock(&dir.join("identity.uuid.lock"))?;
        let id = generated_id(&read(&identity, 37)?)?;
        super::peer::host::world(&dir, &[id], false)?;
        eprintln!("Server stopped, save and identity locks released");
        Ok(())
    })();
    if stop.is_err() || cleanup.is_err() {
        eprintln!("Shutdown or post-run validation failed");
    }
    result.and(stop).and(cleanup)
}
