use super::*;
use exa_client_runtime::input::{Button, Capture, Edge, Event, Key};

impl Trial {
    fn strafe(&mut self, edge: Edge) -> Result<()> {
        for key in [Key::A, Key::CtrlLeft] {
            let e = self.game.event(
                Event::Key {
                    physical: key,
                    logical: key,
                    edge,
                    modifiers: Default::default(),
                },
                false,
            );
            ensure!(e.intent.is_none() && e.dispatch.is_none());
        }
        Ok(())
    }

    pub(super) fn cross(&mut self) -> Result<()> {
        let _ = self.game.focus(true);
        for edge in [Edge::Press, Edge::Release] {
            let e = self.game.event(Event::Button(Button::Left, edge), false);
            ensure!(e.intent.is_none() && e.dispatch.is_none());
        }
        ensure!(self.game.capture() == Capture::Captured);
        let view = self.game.camera().context("Missing camera")?.view;
        let _ = self.game.event(
            Event::Motion {
                dx: -f64::from(view.yaw) / 0.0025,
                dy: (f64::from(view.pitch) + 0.55) / 0.0025,
            },
            false,
        );
        self.strafe(Edge::Press)?;
        let mut clock = Instant::now();
        for i in 0..60 {
            let dt = clock.elapsed().as_secs_f32().min(0.1);
            clock = Instant::now();
            self.step("west", dt)?
                .context("Lost terrain during flight")?;
            let camera = self.game.camera().context("Lost camera")?;
            ensure!(camera.view.yaw.cos() > 0.99999 && (camera.view.pitch + 0.55).abs() < 1e-5);
            self.photo(&format!("west-{i:02}"), camera)?;
        }
        self.strafe(Edge::Release)?;
        let _ = self.game.focus(false);
        self.step("release", 1. / 30.)?;
        ensure!(self.game.frame().world.body.position[0] < -192.);
        self.wait("boundary", 60, |g, r| {
            guard(r) && g.frame().world.distant.center[0] < -12
        })?;
        let _ = self.game.focus(true);
        Ok(())
    }
}
