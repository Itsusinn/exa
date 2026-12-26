use super::{inputs, Client3d, PreparedScene};
use exa_protocol::{Body, PlayerInput};
use exa_simulation::{grid::Grid, step_player_with_frontier, Mobility};

struct Walk<'a> {
    scene: &'a PreparedScene,
    terrain: &'a Grid,
    flying: bool,
    mobility: Mobility,
}

impl Walk<'_> {
    fn step(&self, mut body: Body, input: PlayerInput) -> Body {
        step_player_with_frontier(
            &mut body,
            input,
            self.flying,
            self.terrain,
            self.scene.walkers(),
            self.mobility,
            self.scene.obstacles(),
        );
        body
    }
}

impl Client3d {
    /// Same anchor for new authority, terrain replacement and equipment changes.
    pub(in crate::voxel) fn replay_online(&mut self) {
        let mobility = self.mobility();
        let Some(frame) = self.online.as_mut().and_then(|s| s.published.as_mut()) else {
            return;
        };
        if let Some(driver) = &mut frame.prediction {
            // The driver retains both the pause reason and the last complete sample.
            let _ = driver.replay(&self.terrain, &self.pending);
            self.body = driver.sample().body;
        } else {
            let walk = Walk {
                scene: &frame.scene,
                terrain: &self.terrain,
                flying: self.flying,
                mobility,
            };
            self.body = inputs::replay(
                &self.pending,
                self.authoritative_body,
                |body| walk.terrain.nearby_known(body.position),
                |body, input| walk.step(body, input),
            );
        }
    }

    /// Called exactly once after inputs::submit has enqueued this control.
    pub(in crate::voxel) fn predict_online(&mut self, input: PlayerInput) {
        let mobility = self.mobility();
        let Some(frame) = self.online.as_mut().and_then(|s| s.published.as_mut()) else {
            return;
        };
        if let Some(driver) = &mut frame.prediction {
            let _ = driver.step(&self.terrain, input);
            self.body = driver.sample().body;
        } else if self.terrain.nearby_known(self.body.position) {
            let walk = Walk {
                scene: &frame.scene,
                terrain: &self.terrain,
                flying: self.flying,
                mobility,
            };
            self.body = walk.step(self.body, input);
        }
    }
}
