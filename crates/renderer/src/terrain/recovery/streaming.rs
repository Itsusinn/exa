//! Walk across a negative chunk boundary on the QUIC runway fixture and audit mesh eviction.
use super::visit::key;
use super::*;
use exa_client_runtime::input::{Button, Capture, Edge, Event, Key as Physical};
use exa_protocol::column_at;

impl Trial {
    fn has_near_surface(&self, target: [i32; 3]) -> bool {
        self.terrain.surfaces().any(|s| {
            matches!(s.ticket, Ticket::Near { origin, .. } if origin == target)
                && !s.solid.is_empty()
        })
    }

    fn has_resident_near(&self, target: [i32; 3]) -> bool {
        self.terrain
            .resident
            .keys()
            .any(|t| matches!(t, Ticket::Near { origin, .. } if *origin == target))
    }

    fn verify_strip(&self, x: i32, center_z: i32, present: bool) -> Result<()> {
        let blocks = &self.game.frame().world.terrain.blocks;
        for z in center_z - 3..=center_z + 3 {
            for y in 0..8 {
                let origin = [x, y * 16, z * 16];
                ensure!(
                    blocks.contains_key(&origin) == present
                        && self.has_resident_near(origin) == present,
                    "Unexpected client or renderer residency at {origin:?}, expected {present}"
                );
            }
        }
        Ok(())
    }

    fn negative_walk(&mut self, start: &Startup) -> Result<()> {
        self.enter_world()?;
        let source = self
            .game
            .frame()
            .frontier_source
            .context("Missing session")?;
        let identity = fs::read_to_string(self.dir.join("client.uuid"))?;
        ensure!(identity == "5b5b5b5b-5b5b-5b5b-5b5b-5b5b5b5b5b5b\n");
        let start_pos = self.game.frame().world.authoritative_body().position;
        ensure!(
            start_pos[0] < -32.0,
            "Saved negative position was not restored: {start_pos:?}"
        );
        self.verify_near("initial negative runway")?;
        ensure!(
            self.has_near_surface([-48, 0, 32]),
            "Negative terrain mesh [-48, 0, 32] missing"
        );
        let [old_center, center_z] = column_at(start_pos);
        ensure!([old_center, center_z] == [-3, 1]);
        let obsolete = [(old_center + 3) * 16, 0, 32];
        let incoming = [(old_center - 4) * 16, 0, 32];
        ensure!(
            self.has_near_surface(obsolete),
            "Old edge mesh {obsolete:?} missing before walk"
        );
        self.verify_strip(obsolete[0], center_z, true)?;
        self.verify_strip(incoming[0], center_z, false)?;
        let destination = (old_center * 16) as f32 - 2.0;

        // First left click captures virtual pointer without issuing a world action.
        ensure!(self.game.capture() == Capture::Free);
        for edge in [Edge::Press, Edge::Release] {
            let effect = self.game.event(Event::Button(Button::Left, edge), false);
            ensure!(effect.dispatch.is_none());
        }
        ensure!(self.game.capture() == Capture::Captured);
        let camera = self.game.camera().context("No camera")?;
        let _ = self.game.event(
            Event::Motion {
                dx: f64::from(-camera.view.yaw) / 0.0025,
                dy: f64::from(camera.view.pitch + 0.1) / 0.0025,
            },
            false,
        );

        key(&mut self.game, Physical::A, Edge::Press);
        let mut steps = 0;
        for _ in 0..480 {
            let _ = self.game.tick(1.0 / 30.0);
            let w = self.game.frame().world;
            let (seq, input) = w.pending.back().context("Missing walking input")?;
            ensure!(*seq > steps && input.strafe == -1.0 && !input.attack && !input.pickup);
            steps = *seq;
            let blocks = w.terrain.blocks.len();
            ensure!(
                blocks <= 392,
                "Client cache exceeded 392 sections: {blocks}"
            );
            let frame = self.terrain.update(&mut self.game, |v| Ok(Rc::from(v)))?;
            ensure!(
                frame.near_error.is_none() && frame.near_current() <= 392 && frame.attempts <= 2
            );
            if self.game.frame().world.authoritative_body().position[0] < destination {
                break;
            }
            thread::sleep(Duration::from_secs_f64(1.0 / 30.0));
        }
        key(&mut self.game, Physical::A, Edge::Release);
        ensure!(
            self.game.frame().world.authoritative_body().position[0] < destination,
            "Failed to cross the boundary in 480 ticks"
        );
        self.wait("crossed", |g, r| {
            let w = g.frame().world;
            w.pending.is_empty()
                && w.authoritative_body().grounded
                && w.authoritative_body().position[0] < destination
                && w.terrain.blocks.len() == 392
                && w.terrain.blocks.contains_key(&incoming)
                && !w.terrain.blocks.contains_key(&obsolete)
                && r.near_current == 392
        })?;
        let arrived = self.game.frame().world.authoritative_body().position;
        ensure!(
            self.has_near_surface(incoming),
            "Incoming negative edge {incoming:?} not rendered"
        );
        // Wait past the 3-second fallback retention window so obsolete near sections are evicted.
        let settle = Instant::now();
        self.wait("evict", |_, r| {
            settle.elapsed() >= Duration::from_millis(3200)
                && r.near_current == 392
                && r.fallback_sections == 0
        })?;
        self.verify_strip(obsolete[0], center_z, false)?;
        self.verify_strip(incoming[0], center_z, true)?;
        self.verify_near("crossed negative boundary")?;
        eprintln!(
            "Walked west through input {steps} from {start_pos:?} to {arrived:?}; installed {incoming:?}, evicted {obsolete:?}"
        );

        // Save, stop, and reopen with the same identity to verify persisted negative position and meshes.
        self.stop(false)?;
        let _ = self.game.start(start, settings::Mode::Sandbox)?;
        self.wait("reopen", |g, r| {
            let w = g.frame().world;
            w.authoritative_body().grounded
                && w.authoritative_body().position[0] < destination
                && w.terrain.blocks.contains_key(&incoming)
                && !w.terrain.blocks.contains_key(&obsolete)
                && r.near_current == 392
        })?;
        let f = self.game.frame();
        ensure!(
            f.frontier_source.is_some_and(|s| s != source)
                && fs::read_to_string(self.dir.join("client.uuid"))? == identity
                && !f.world.flying
                && f.world
                    .authoritative_body()
                    .position
                    .into_iter()
                    .zip(arrived)
                    .all(|(a, b)| (a - b).abs() < 0.1)
        );
        ensure!(self.has_near_surface(incoming));
        self.verify_strip(obsolete[0], center_z, false)?;
        self.verify_strip(incoming[0], center_z, true)?;
        self.verify_near("reopened negative boundary")?;
        Ok(())
    }
}

#[test]
#[ignore = "Requires a fresh EXA_TERRAIN_RUN prepared by prepare_negative_streaming and exclusive loopback"]
fn negative_streaming() -> Result<()> {
    run_isolated(true, Trial::negative_walk)
}
