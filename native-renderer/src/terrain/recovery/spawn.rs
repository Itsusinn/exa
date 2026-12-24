//! Walk on the generated surface, collect the initial supply and compare the near meshes after return.
use super::*;
use exa_native_client::input::{Button, Capture, Edge, Event, Key as Physical};
use exa_protocol::{column_at, FIELD_SUPPLIES};

fn key(g: &mut Controller, key: Physical, edge: Edge) {
    let _ = g.event(
        Event::Key {
            physical: key,
            logical: key,
            edge,
            modifiers: Default::default(),
        },
        false,
    );
}

fn close(p: [f32; 3], expected: [f32; 3]) -> bool {
    p.into_iter()
        .zip(expected)
        .all(|(v, n)| (v - n).abs() < 0.1)
}

impl Trial {
    fn spawn_meshes(&mut self, center: [i32; 2]) -> Result<Snapshot> {
        let frame = self.terrain.update(&mut self.game, |v| Ok(Rc::from(v)))?;
        ensure!(frame.destination_ready() && frame.near_current() == 392);
        let mut near = self.snapshot()?;
        near.retain(|k, _| matches!(k, Key::Near(_)));
        for [x, z] in (center[0] - 3..=center[0] + 3)
            .flat_map(|x| (center[1] - 3..=center[1] + 3).map(move |z| [x, z]))
        {
            let mut solid = false;
            for y in 0..8 {
                let origin = [x * 16, y * 16, z * 16];
                solid |= near
                    .get(&Key::Near(origin))
                    .context("Missing near section")?
                    .split
                    > 0;
            }
            ensure!(solid, "Empty column at {x} {z}");
        }
        Ok(near)
    }

    fn walk(&mut self, spawn: [f32; 3]) -> Result<()> {
        let game = &mut self.game;
        ensure!(game.capture() == Capture::Free);
        for edge in [Edge::Press, Edge::Release] {
            let _ = game.event(Event::Button(Button::Left, edge), false);
        }
        ensure!(game.capture() == Capture::Captured);
        key(game, Physical::W, Edge::Press);
        key(game, Physical::Space, Edge::Press);
        let mut peak = spawn[1];
        let mut commands = 0;
        for tick in 0..12 {
            key(game, Physical::G, Edge::Press);
            let _ = game.tick(1. / 30.);
            key(game, Physical::G, Edge::Release);
            if tick == 0 {
                key(game, Physical::Space, Edge::Release);
            }
            let w = game.frame().world;
            let (id, input) = w.pending.back().context("No pending input")?;
            ensure!(
                *id > commands && input.forward == 1. && input.jump == (tick == 0) && input.pickup
            );
            commands = *id;
            peak = peak.max(w.authoritative_body().position[1]);
            let frame = self.terrain.update(game, |v| Ok(Rc::from(v)))?;
            ensure!(frame.near_error.is_none() && frame.attempts <= 2);
            thread::sleep(Duration::from_secs_f64(1. / 30.));
        }
        key(game, Physical::W, Edge::Release);
        self.wait("ack", |g, _| {
            let w = g.frame().world;
            w.pending.is_empty() && w.ground_items().is_empty() && w.inventory.iter().count() == 1
        })?;
        let w = self.game.frame().world;
        let [x, y, z] = w.authoritative_body().position;
        let distance = (x - spawn[0]).hypot(z - spawn[2]);
        let item = w.inventory.iter().next().unwrap();
        ensure!(item.item_id == FIELD_SUPPLIES && item.instance.is_none() && item.quantity == 1);
        ensure!(
            peak.max(y) > spawn[1] + 0.1 && distance > 0.2,
            "No jump or travel: {peak}, {distance}"
        );
        ensure!(close(w.body.position, [x, y, z]));
        eprintln!("Acknowledged through input {commands}, jump peak {peak}, distance {distance}, one supply");
        Ok(())
    }

    fn journey(&mut self, start: &Startup) -> Result<()> {
        let _ = self.game.focus(true);
        let _ = self.game.menu_presented();
        let _ = self.game.menu_presented();
        self.wait("birth", |g, r| {
            let f = g.frame();
            f.connected
                && f.local_running
                && f.world.body.grounded
                && r.near_current == 392
                && r.level.is_some()
        })?;
        let f = self.game.frame();
        let source = f.frontier_source.context("No spawn session")?;
        let identity = fs::read(self.dir.join("client.uuid"))?;
        let w = f.world;
        let spawn = w.authoritative_body().position;
        let center = column_at(spawn);
        eprintln!(
            "Landing {spawn:?}, ground items {}, stacks {}",
            w.ground_items().len(),
            w.inventory.iter().count()
        );
        ensure!(
            spawn[1] != 7. && w.ground_items().len() == 1 && w.inventory.iter().next().is_none()
        );
        ensure!(
            w.ground_items()[0].item_id == FIELD_SUPPLIES
                && close(w.ground_items()[0].position, spawn)
        );
        eprintln!("Grounded at {spawn:?}, center {center:?}");
        let meshes = self.spawn_meshes(center)?;
        self.walk(spawn)?;
        let bag = self.game.frame().world.inventory.clone();
        self.command("/fly on")?;
        self.wait("ascend", |g, _| g.frame().world.flying)?;
        thread::sleep(Duration::from_millis(620));
        let [x, y, z] = spawn;
        let view = [x + 12., y + 25., z + 24.];
        self.command(&format!("/tp {} {} {}", view[0], view[1], view[2]))?;
        self.wait("overview", |g, r| {
            let w = g.frame().world;
            w.flying
                && close(w.authoritative_body().position, view)
                && w.distant.center == column_at(view)
                && r.near_current == 392
                && r.level.is_some()
        })?;
        ensure!(column_at(view) != center);
        let _ = self.spawn_meshes(column_at(view))?;
        thread::sleep(Duration::from_millis(620));
        self.command("/spawn")?;
        for restart in [false, true] {
            if restart {
                self.stop(false)?;
                let _ = self.game.start(start, settings::Mode::Sandbox)?;
            }
            self.wait(if restart { "reopen" } else { "return" }, |g, r| {
                let w = g.frame().world;
                close(w.authoritative_body().position, spawn)
                    && w.distant.center == center
                    && r.near_current == 392
                    && r.level.is_some()
            })?;
            let f = self.game.frame();
            ensure!(f.frontier_source.is_some_and(|s| (s != source) == restart));
            ensure!(fs::read(self.dir.join("client.uuid"))? == identity);
            ensure!(f.world.ground_items().is_empty());
            ensure!(
                f.world.inventory.slots == bag.slots && f.world.inventory.selected == bag.selected
            );
            ensure!(restart || f.world.inventory.revision == bag.revision);
            ensure!(!restart || (!f.world.flying && f.world.authoritative_body().grounded));
            let current = self.spawn_meshes(center)?;
            for (key, mesh) in &meshes {
                let new = &current[key];
                ensure!(
                    mesh.vertices == new.vertices
                        && mesh.split == new.split
                        && mesh.anchors == new.anchors,
                    "Near mesh changed at {key:?}"
                );
            }
            eprintln!("Verified 392 near meshes and one retained supply, restart={restart}");
        }
        Ok(())
    }
}

#[test]
#[ignore = "Requires a fresh EXA_TERRAIN_RUN and exclusive sandbox loopback"]
fn natural_spawn() -> Result<()> {
    isolated(Trial::journey)
}
