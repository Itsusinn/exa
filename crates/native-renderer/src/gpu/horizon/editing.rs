//! Exercise R7 ground edits through virtual input, a real sandbox and Vulkan uploads.
use super::*;
use exa_native_client::{
    controller::Ui,
    input::{Button, Capture, Edge, Event, Panel},
    weather::{Options, Replay},
};
use exa_protocol::AIR;

const CELL: [i32; 3] = [36, 24, 28];
const SUPPORT: [i32; 3] = [36, 23, 28];

fn click(game: &mut Controller, button: Button, edit: bool) -> Result<()> {
    let action = game.event(Event::Button(button, Edge::Press), false);
    ensure!(
        action.dispatch == edit.then_some(Ok(())),
        "Unexpected {button:?} event: {action:?}"
    );
    ensure!(game
        .event(Event::Button(button, Edge::Release), true)
        .dispatch
        .is_none());
    Ok(())
}

fn aim(game: &mut Controller, target: [i32; 3]) -> Result<Camera> {
    let camera = game.camera().context("Missing camera")?;
    let [x, y, z]: [f32; 3] = std::array::from_fn(|i| target[i] as f32 + 0.5 - camera.eye[i]);
    let _ = game.event(
        Event::Motion {
            dx: f64::from(x.atan2(-z) - camera.view.yaw) / 0.0025,
            dy: f64::from(camera.view.pitch - y.atan2(x.hypot(z))) / 0.0025,
        },
        false,
    );
    game.camera().context("Lost camera after aiming")
}

fn buffer(t: &Trial, origin: [i32; 3]) -> Result<&wgpu::Buffer> {
    t.renderer
        .terrain()
        .surfaces()
        .find(|s| matches!(s.ticket, Ticket::Near {origin: p, ..} if p == origin))
        .map(|s| s.buffer)
        .with_context(|| format!("No surface in {origin:?}"))
}

fn shelter(t: &Trial, start: &Startup, replay: &mut Replay, open: bool) -> Result<()> {
    let options = Options {
        features: &start.features,
        settings: &settings::Settings::default(),
        focused: true,
        menu_visible: false,
        gi_ready: false,
    };
    let mut cam = t.game.camera().context("No exposure camera")?;
    cam.eye = CELL.map(|x| x as f32 + 0.5);
    let p = replay
        .present(
            &t.game,
            cam,
            Duration::from_secs(41760),
            options,
            0.13,
            None,
        )
        .context("Missing V7 weather")?;
    eprintln!(
        "Surface revision {}, exposure {}",
        p.sample_revision, p.exposure
    );
    ensure!(p.exposure == if open { 1. } else { 0. });
    Ok(())
}

impl Trial {
    fn edit_view(&mut self, name: &str, cam: Camera) -> Result<Vec<[u8; 4]>> {
        let bytes = self.photo(name, cam)?;
        super::sites::check_depth(&bytes, cam, &self.game)?;
        // Keep a fixed 160 by 160 patch around the crosshair. Far loading can change the skyline.
        let mut patch = Vec::with_capacity(160 * 160);
        let (depth, tail) = bytes[1280 * 800 * 4..].as_chunks::<4>();
        ensure!(tail.is_empty() && depth.len() == 1280 * 800);
        for row in &depth.as_chunks::<1280>().0[320..480] {
            patch.extend_from_slice(&row[560..720]);
        }
        Ok(patch)
    }

    fn editing(&mut self, start: &Startup) -> Result<()> {
        self.login()?;
        self.wait("surface", 60, |g, r| {
            guard(r) && g.frame().world.authoritative_body().grounded
        })?;
        let id = std::fs::read(self.out.join("client.uuid"))?;
        let source = self
            .game
            .frame()
            .frontier_source
            .context("Missing session")?;
        ensure!(self.game.capture() == Capture::Free);
        click(&mut self.game, Button::Left, false)?;
        ensure!(self.game.capture() == Capture::Captured);
        let camera = aim(&mut self.game, CELL)?;
        ensure!(self.game.block_target() == Some(CELL));
        let w = self.game.frame().world;
        let block = w.terrain.get(CELL);
        let registry = w.item_registry.as_ref().context("Missing item registry")?;
        let item = registry
            .block_item_id(block)
            .context("Missing block item")?
            .to_owned();
        let label = registry.display_name(&item).to_owned();
        ensure!(item.starts_with("exa:") && !label.is_empty() && w.inventory.is_empty());

        let mut replay = Replay::default();
        shelter(self, start, &mut replay, false)?;
        let original = self.edit_view("original", camera)?;
        let mut hole = None;
        let far = buffer(self, [48, 0, 48])?.clone();
        let mut local = buffer(self, [32, 16, 16])?.clone();
        for (phase, button) in [
            ("mine", Button::Left),
            ("place", Button::Right),
            ("remine", Button::Left),
        ] {
            let mining = button == Button::Left;
            let target = if mining { CELL } else { SUPPORT };
            aim(&mut self.game, target)?;
            ensure!(self.game.block_target() == Some(target));
            let before = self.game.frame().world.inventory.revision;
            click(&mut self.game, button, true)?;
            self.wait(phase, 30, |g, r| {
                let w = g.frame().world;
                w.inventory.revision > before
                    && w.terrain.get(CELL) == if mining { AIR } else { block }
                    && guard(r)
            })?;
            let w = self.game.frame().world;
            let bag = &w.inventory;
            ensure!(bag.selected == 0 && bag.iter().count() == usize::from(mining));
            if mining {
                let entry = bag.slots[0].as_ref().context("Empty hotbar")?;
                ensure!(entry.item_id == item && entry.quantity == 1 && entry.instance.is_none());
                ensure!(w
                    .item_registry
                    .as_ref()
                    .is_some_and(|r| r.display_name(&entry.item_id) == label));
            }
            shelter(self, start, &mut replay, mining)?;
            ensure!(
                buffer(self, [48, 0, 48])? == &far,
                "Unrelated surface replaced at [48, 0, 48]"
            );
            let next = buffer(self, [32, 16, 16])?;
            ensure!(next != &local, "Edited buffer unchanged");
            local = next.clone();
            let patch = self.edit_view(phase, camera)?;
            if mining {
                let changed = original.iter().zip(&patch).filter(|(a, b)| a != b).count();
                ensure!(changed > 1000);
                eprintln!("{phase}: {changed} changed depth samples, retained [48, 0, 48]");
                if let Some(previous) = &hole {
                    ensure!(*previous == patch);
                } else {
                    hole = Some(patch);
                }
            } else {
                ensure!(patch == original, "Placement did not restore the surface");
            }
            let tick = server_tick(&self.game)?;
            self.wait("cooldown", 5, |g, _| {
                server_tick(g).is_ok_and(|n| n >= tick + 9)
            })?;
        }
        drop((far, local));
        aim(&mut self.game, SUPPORT)?;
        ensure!(self.game.block_target() == Some(SUPPORT));
        let bag = self.game.frame().world.inventory.clone();
        let _ = self.game.set_ui(Ui {
            panel: Panel::Inventory,
            ..Default::default()
        });
        ensure!(self.game.capture() == Capture::Free);
        click(&mut self.game, Button::Right, false)?;
        let tick = server_tick(&self.game)?;
        self.wait("inventory", 5, |g, _| {
            server_tick(g).is_ok_and(|n| n >= tick + 9)
        })?;
        ensure!(
            self.game.frame().world.inventory == bag
                && self.game.frame().world.terrain.get(CELL) == AIR
        );
        let _ = self.game.set_ui(Ui::default());
        self.stop(false)?;
        let _ = self.game.start(start, settings::Mode::Sandbox)?;
        self.wait("reopen", 60, |g, r| {
            guard(r) && g.frame().world.authoritative_body().grounded
        })?;
        let f = self.game.frame();
        ensure!(
            f.frontier_source.is_some_and(|s| s != source)
                && std::fs::read(self.out.join("client.uuid"))? == id
        );
        ensure!(f.world.terrain.get(CELL) == AIR && f.world.inventory.slots == bag.slots);
        click(&mut self.game, Button::Left, false)?;
        let current = aim(&mut self.game, CELL)?;
        ensure!(self.game.block_target() != Some(CELL) && at(current.eye, camera.eye));
        shelter(self, start, &mut replay, true)?;
        ensure!(Some(self.edit_view("reopened", camera)?) == hole);
        Ok(())
    }
}

fn server_tick(game: &Controller) -> Result<u64> {
    game.frame()
        .world
        .online()
        .and_then(|s| s.tick())
        .context("Missing server tick")
}

#[test]
#[ignore = "Requires fresh EXA_SITE_DIR, exclusive loopback and named Vulkan hardware"]
fn edit_and_reopen() -> Result<()> {
    run_sandbox(
        probe::open_images("EXA_SITE_DIR", "editing")?,
        Trial::editing,
    )
}
