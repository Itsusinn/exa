//! Drive a fresh sandbox over TLS. Freeze only the visual clock between action samples.
use super::*;
use crate::{
    gpu::{probe, Renderer, WorldView},
    ground::Ground,
    materials::Maps,
};
use anyhow::{ensure, Context, Result};
use exa_client_runtime::{
    controller::{Effects, Gesture},
    input::{Button, Capture, Edge, Event, Key, Mode},
    settings::Startup,
    Controller, Flow, Frame,
};
use exa_protocol::AIR;
use std::{
    path::PathBuf,
    thread,
    time::{Duration, Instant},
};

const SIZE: [u32; 2] = [1280, 800];

struct Trial {
    game: Controller,
    actors: Actors,
    renderer: Renderer,
    ground: Ground,
    reader: probe::Reader,
    out: PathBuf,
    clock: f64,
}

fn quiet(e: Effects<'_>) -> Result<()> {
    ensure!(e == Effects::default(), "unexpected controller output");
    Ok(())
}

impl Trial {
    fn step(&mut self, elapsed: f32, dt: f32) -> Result<bool> {
        quiet(self.game.tick(elapsed))?;
        let gesture = self.game.take_gesture();
        let feedback = self.game.take_feedback();
        ensure!(!feedback.hurt, "unplanned damage");
        if let Some(ref hit) = feedback.contact {
            eprintln!("confirmed {hit:?}");
        }
        let f = self.game.frame();
        ensure!(!matches!(f.flow, Flow::Home | Flow::Exited) && !f.local_error);
        if let Some(cam) = self.game.camera() {
            self.actors.update_view(
                &f.render(),
                cam.eye,
                dt,
                self.game.capture() == Capture::Captured,
                gesture,
            );
            self.actors
                .interactions(cam, self.game.block_hint(), feedback, true);
        }
        self.clock += f64::from(dt);
        self.ground.update(&f.render());
        self.renderer.update_items(&self.ground, self.clock)?;
        let scene = self.renderer.update(&mut self.game)?;
        ensure!(scene.near_error.is_none() && scene.far_error.is_none());
        Ok(scene.near_current() == 392
            && scene.near_columns() == 49
            && scene.work.near_pending == 0)
    }

    fn wait(&mut self, phase: &str, done: impl Fn(&Frame<'_>) -> bool) -> Result<()> {
        let deadline = Instant::now() + Duration::from_secs(45);
        loop {
            if self.step(0., 0.)? && done(&self.game.frame()) {
                eprintln!(
                    "settled {phase} at tick {:?}, inventory revision {}, particles {}",
                    self.game.frame().world.online().and_then(|s| s.tick()),
                    self.game.frame().world.inventory.revision,
                    self.actors.particle_count()
                );
                return Ok(());
            }
            ensure!(Instant::now() < deadline, "timeout in {phase}");
            thread::sleep(Duration::from_millis(5));
        }
    }

    fn cooldown(&mut self) -> Result<()> {
        let t = self
            .game
            .frame()
            .world
            .online()
            .and_then(|s| s.tick())
            .context("missing tick")?;
        self.wait("cooldown", |f| {
            f.world.online().and_then(|s| s.tick()) >= Some(t + 9)
        })
    }

    fn aim(&mut self, target: Vec3) -> Result<()> {
        let camera = self.game.camera().context("missing camera")?;
        let d = target - Vec3::from(camera.eye);
        let dx = f64::from(d.x.atan2(-d.z) - camera.view.yaw) / 0.0025;
        let dy = f64::from(camera.view.pitch - d.y.atan2(d.x.hypot(d.z))) / 0.0025;
        quiet(self.game.event(Event::Motion { dx, dy }, false))
    }

    fn click(&mut self, button: Button, edit: bool) -> Result<()> {
        let e = self.game.event(Event::Button(button, Edge::Press), false);
        ensure!(e.dispatch == edit.then_some(Ok(())) && e.cursor.is_none() && e.intent.is_none());
        quiet(self.game.event(Event::Button(button, Edge::Release), true))
    }

    fn tap(&mut self, key: Key) -> Result<()> {
        for edge in [Edge::Press, Edge::Release] {
            quiet(self.game.event(
                Event::Key {
                    physical: key,
                    logical: key,
                    edge,
                    modifiers: Default::default(),
                },
                false,
            ))?;
        }
        self.step(1. / 30., 0.)?;
        Ok(())
    }

    fn shot(&mut self, name: &str, expected: usize) -> Result<Vec<u8>> {
        let camera = self.game.camera().context("missing camera")?;
        let count = expected;
        ensure!(
            self.actors.particle_count() == count,
            "{name} expected {count} fragments, got {}",
            self.actors.particle_count()
        );
        let view = WorldView {
            camera,
            size: SIZE,
            seconds: self.clock,
            equipment: false,
            actors: &self.actors,
        };
        self.reader
            .capture(&self.out, name, SIZE, |encoder, color, depth| {
                let (draws, _, _) = self.renderer.encode_world(encoder, color, depth, view)?;
                eprintln!(
                    "{name} visible={} hands={} terrain={} gesture={:?}",
                    draws.particles,
                    draws.hand_calls,
                    draws.photo,
                    self.actors.gesture()
                );
                ensure!(draws.photo > 0 && (draws.particles > 0) == (count > 0));
                ensure!((draws.hand_calls > 0) == (self.game.capture() == Capture::Captured));
                Ok(())
            })
    }

    fn check_burst(&mut self, name: &str, count: usize, age: f32) -> Result<()> {
        ensure!(self.step(0., age)?);
        let raw = self.shot(name, count)?;
        let hidden = std::mem::take(&mut self.actors.debris);
        let reference = self.shot(&format!("{name}-reference"), 0)?;
        self.actors.debris = hidden;
        let plane = raw.len() / 2;
        ensure!(
            raw[plane..] == reference[plane..],
            "particle pass wrote depth"
        );
        let pixels = raw[..plane]
            .as_chunks::<4>()
            .0
            .iter()
            .zip(reference[..plane].as_chunks::<4>().0)
            .filter(|(a, b)| a != b)
            .count();
        eprintln!("{name} changed {pixels} pixels");
        ensure!(pixels > 12, "{name} contrast missing or unexpected");
        Ok(())
    }

    fn play(&mut self) -> Result<()> {
        quiet(self.game.focus(true))?;
        quiet(self.game.menu_presented())?;
        quiet(self.game.menu_presented())?;
        self.wait("enter", |f| {
            f.world.ready && f.world.inventory.is_empty() && !f.world.ground_items().is_empty()
        })?;
        let f = self.game.frame();
        ensure!(f.connected && f.local_running && !f.demo);
        let [x, y, z] = f.world.body.position;
        let cell = [x.floor() as i32 + 1, y.round() as i32 - 1, z.floor() as i32];
        let target = Vec3::from(cell.map(|n| n as f32)) + Vec3::splat(0.5);
        let block = f.world.terrain.get(cell);
        ensure!(block != AIR);
        self.click(Button::Left, false)?;
        self.aim(target)?;
        ensure!(self.step(0., 0.)?);
        self.shot("ready", 0)?;
        self.click(Button::Left, true)?;
        self.wait("mine", |f| {
            f.world.terrain.get(cell) == AIR
                && f.world.inventory.revision == 1
                && f.world.inventory.slots[0].is_some()
        })?;
        self.check_burst("mine", 9, 0.14)?;
        self.cooldown()?;
        self.step(0., 0.6)?;
        self.aim(target - Vec3::Y)?;
        self.click(Button::Right, true)?;
        self.wait("place", |f| {
            f.world.terrain.get(cell) == block
                && f.world.inventory.revision == 2
                && f.world.inventory.is_empty()
        })?;
        self.check_burst("place", 5, 0.12)?;
        self.cooldown()?;
        self.step(0., 0.6)?;
        let drop = self.game.frame().world.ground_items()[0].clone();
        self.aim(Vec3::from(drop.position) + Vec3::Y * 0.28)?;
        self.shot("drop", 0)?;
        self.tap(Key::G)?;
        self.wait("pickup", |f| {
            f.world.inventory.revision == 3
                && !f.world.ground_items().iter().any(|d| d.id == drop.id)
        })?;
        ensure!(self.ground.get(drop.id).is_none());
        let slot = self.game.frame().world.inventory.slots[0]
            .as_ref()
            .context("missing supply")?;
        ensure!(slot.quantity == 1 && slot.item_id == drop.item_id);
        self.check_burst("pickup", 5, 0.12)?;
        quiet(self.game.focus(false))?;
        self.step(0., 0.)?;
        self.shot("blur", 0)?;
        quiet(self.game.focus(true))?;
        self.click(Button::Left, false)?;
        self.aim(target)?;
        self.step(0., 0.)?;
        self.tap(Key::F)?;
        ensure!(self.actors.gesture() == Some(Gesture::Melee));
        self.step(0., 0.17)?;
        self.shot("swing", 0)?;
        self.click(Button::Right, true)?;
        self.wait("reject", |f| !f.world.container_error.is_empty())?;
        let f = self.game.frame();
        ensure!(
            f.world.container_error.contains("不是可放置方块"),
            "unexpected edit error"
        );
        ensure!(f.world.inventory.revision == 3 && f.world.terrain.get(cell) == block);
        self.shot("rejected", 0)?;
        self.cooldown()?;
        self.click(Button::Left, true)?;
        self.click(Button::Left, true)?;
        self.wait("overlap", |f| {
            f.world.inventory.revision == 4 && f.world.terrain.get(cell) == AIR
        })?;
        self.cooldown()?;
        self.shot("overlap", 0)?;
        Ok(())
    }

    fn stop(&mut self) -> Result<()> {
        quiet(self.game.request_exit())?;
        let deadline = Instant::now() + Duration::from_secs(30);
        loop {
            quiet(self.game.tick(0.))?;
            let f = self.game.frame();
            ensure!(
                !f.local_error && Instant::now() < deadline,
                "save or shutdown failed"
            );
            if f.flow == Flow::Exited && !f.local_running && !f.shutdown_pending && !f.connected {
                break;
            }
            thread::sleep(Duration::from_millis(5));
        }
        self.renderer.reset(&mut self.game);
        Ok(())
    }
}

fn trial(mut renderer: Renderer, out: PathBuf, play: fn(&mut Trial) -> Result<()>) -> Result<()> {
    ensure!(renderer.install_materials(&Maps::load()?)?);
    let reader = probe::Reader::new(&renderer);
    let start =
        Startup::resolve(
            ["--singleplayer", "--fov", "72"],
            &out,
            Some(&out),
            |key| match key {
                "EXA_SAVE_PATH" => Some(out.join("world.bin").into_os_string()),
                _ => None,
            },
        )?;
    let (mut game, _) =
        Controller::open_with_launcher(&start, Mode::Virtual, exa_local_server::start)?;
    ensure!(game.set_identity_path(out.join("client.uuid")));
    let mut t = Trial {
        game,
        actors: Actors::default(),
        ground: Ground::default(),
        renderer,
        reader,
        out,
        clock: 0.,
    };
    let result = play(&mut t);
    t.stop()?;
    result
}

#[test]
#[ignore = "isolated local TLS sandbox and exclusive Vulkan readback"]
fn articulated() -> Result<()> {
    let (r, out) = probe::open("EXA_M9D_DIR", "articulated")?;
    trial(r, out, Trial::play)
}

#[test]
#[ignore = "isolated local TLS world and Vulkan readback in a fresh EXA_AIM_DIR"]
fn block_guides() -> Result<()> {
    let (r, out) = probe::open_images("EXA_AIM_DIR", "guides")?;
    trial(r, out, Trial::excavate)
}

impl Trial {
    fn compare_aim(&mut self, name: &str) -> Result<()> {
        let image = self.shot(name, 0)?;
        let aim = self.actors.aim.take().context("missing guide")?;
        let base = self.shot(&format!("{name}-base"), 0)?;
        if aim.place.is_none() {
            let mut buried = aim;
            buried.cell[1] -= 2;
            self.actors.aim = Some(buried);
            ensure!(
                self.shot("occluded", 0)? == base,
                "buried outline visible through terrain"
            );
        }
        self.actors.aim = Some(aim);
        let plane = base.len() / 2;
        let center = (SIZE[1] / 2 * SIZE[0] + SIZE[0] / 2) as usize * 4;
        ensure!(
            base[plane + center..plane + center + 4] != [0; 4],
            "missing surface depth"
        );
        ensure!(base[plane..] == image[plane..], "guide changed scene depth");
        if name == "pit-blocked" {
            let light = base[center..center + 3].iter().copied().max().unwrap();
            ensure!((25..150).contains(&light), "pit floor brightness {light}");
        }
        let mut changed = 0;
        let mut colored = 0;
        for (a, b) in image[..plane]
            .as_chunks::<4>()
            .0
            .iter()
            .zip(base[..plane].as_chunks::<4>().0)
        {
            if (0..3).any(|i| a[i].abs_diff(b[i]) > 8) {
                changed += 1;
                if let Some(p) = aim.place {
                    let (high, low) = if p.blocked.is_some() { (0, 1) } else { (1, 0) };
                    colored += usize::from(a[high].saturating_sub(a[low]) > 40);
                }
            }
        }
        eprintln!("{name}: {aim:?}, changed {changed}, colored {colored}");
        ensure!(changed > 500 && (aim.place.is_none() || colored > 500));
        Ok(())
    }

    fn excavate(&mut self) -> Result<()> {
        use exa_client_runtime::{
            industry::{narrow_pit, Blocked},
            settings::Shadow,
            weather::{Sky, Weather},
        };
        quiet(self.game.focus(true))?;
        quiet(self.game.menu_presented())?;
        quiet(self.game.menu_presented())?;
        self.renderer.set_sky(Sky::default());
        self.wait("enter", |f| f.world.ready && f.world.inventory.is_empty())?;
        ensure!(self.game.block_hint().is_none());
        self.click(Button::Left, false)?;
        let [x, y, z] = self.game.frame().world.body.position;
        self.aim(v(x + 1., y - 0.5, z))?;
        self.step(0., 0.)?;
        self.compare_aim("surface")?;
        self.aim(v(x, y - 1., z))?;
        let mut mined = 0;
        for revision in 1..=10 {
            self.step(0., 0.)?;
            let cell = self.game.block_hint().context("no floor")?.cell;
            eprintln!(
                "floor {cell:?}, feet {:?}",
                self.game.frame().world.body.position
            );
            self.click(Button::Left, true)?;
            self.wait("excavate", |f| {
                f.world.inventory.revision == revision && f.world.terrain.get(cell) == AIR
            })?;
            if revision == 5 {
                self.check_burst("mine-stone", 9, 0.13)?;
            }
            self.cooldown()?;
            for _ in 0..16 {
                self.step(1. / 30., 1. / 30.)?;
                thread::sleep(Duration::from_millis(33));
            }
            self.wait("land", |f| {
                f.world.body.grounded && f.world.body.position[1] < cell[1] as f32 + 0.1
            })?;
            if revision == 1 {
                self.aim(v(x + 2.5, y - 0.15, z - 0.5))?;
                self.step(0., 0.)?;
                ensure!(self
                    .actors
                    .aim
                    .and_then(|a| a.place)
                    .is_some_and(|p| p.blocked.is_none()));
                self.compare_aim("surface-place")?;
                self.aim(v(x, y - 3., z))?;
            }
            let m = self.game.frame().world;
            mined = revision;
            if revision >= 5 && narrow_pit(m) {
                break;
            }
        }
        ensure!(narrow_pit(self.game.frame().world));
        ensure!(
            self.game
                .block_hint()
                .and_then(|a| a.place)
                .context("no placement")?
                .blocked
                == Some(Blocked::SelfCollision)
        );
        self.renderer.set_sky(Sky::from(Weather {
            seconds: 72000.,
            cloud: 0.,
            wind: 0.,
            rain: 0.,
            snow: 0.,
            wetness: 0.,
        }));
        self.renderer.set_shadows(Some(Shadow::High))?;
        self.renderer.set_indirect(true)?;
        self.step(0., 0.)?;
        probe::settle_light(
            &mut self.renderer,
            self.game.camera().context("missing camera")?,
        )?;
        self.compare_aim("pit-blocked")?;
        self.click(Button::Right, true)?;
        self.wait("rejected", |f| f.world.container_error.contains("身体内"))?;
        ensure!(
            self.game.frame().world.inventory.revision == mined
                && self.actors.particle_count() == 0
        );
        for edge in [Edge::Press, Edge::Release] {
            quiet(self.game.event(
                Event::Key {
                    physical: Key::Space,
                    logical: Key::Space,
                    edge,
                    modifiers: Default::default(),
                },
                false,
            ))?;
            self.step(1. / 30., 1. / 30.)?;
        }
        // Let the authority advance beyond the first locally clear prediction.
        for tick in 0..12 {
            thread::sleep(Duration::from_millis(33));
            self.step(1. / 30., 1. / 30.)?;
            if tick >= 7
                && self
                    .game
                    .block_hint()
                    .and_then(|a| a.place)
                    .is_some_and(|p| p.blocked.is_none())
            {
                // Queue the edit before synchronous readback. Encode the same published frame.
                self.click(Button::Right, true)?;
                self.compare_aim("pit-jump")?;
                self.wait("placed", |f| f.world.inventory.revision == mined + 1)?;
                quiet(self.game.focus(false))?;
                self.step(0., 0.)?;
                ensure!(self.actors.aim.is_none() && self.actors.particle_count() == 0);
                return Ok(());
            }
        }
        anyhow::bail!("jump never cleared the target cell")
    }
}
