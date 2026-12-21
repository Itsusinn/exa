//! Display poses are sampled from the same publication as walkers and the camera.
//! Never substitute interpolated wheel or seat poses into gameplay requests.
use super::{Actors, Frame, Vec3};
use exa_protocol::vehicle::{Driver, VehicleSnapshot};
use std::f32::consts::{PI, TAU};

#[cfg(any(test, feature = "gpu"))]
mod model;
#[cfg(any(test, feature = "gpu"))]
mod render;
#[cfg(any(test, feature = "gpu"))]
mod rider;
#[cfg(any(test, feature = "gpu"))]
pub(crate) use render::Key;
#[cfg(test)]
mod tests;

#[derive(Debug, Default, Clone, Copy, PartialEq, Eq)]
pub struct FleetDraws {
    pub vehicles: usize,
    pub riders: usize,
    pub occupied: usize,
    pub parts: usize,
    pub calls: usize,
}

#[derive(Clone, Copy)]
struct State {
    anchor: Vec3,
    yaw: f32,
    driver: Option<Driver>,
    hp: [Option<u8>; 5],
}

impl From<&VehicleSnapshot> for State {
    fn from(row: &VehicleSnapshot) -> Self {
        Self {
            anchor: row.anchor.into(),
            yaw: row.yaw,
            driver: row.driver,
            hp: row.durability,
        }
    }
}

pub(super) struct Cart {
    state: State,
    wheels: [f32; 2],
    crank: f32,
    pub(super) mark: bool,
}

fn wrap(angle: f32) -> f32 {
    if (-PI..PI).contains(&angle) {
        angle
    } else {
        (angle + PI).rem_euclid(TAU) - PI
    }
}

impl Cart {
    fn new(state: State, mark: bool) -> Self {
        Self {
            state,
            wheels: [0.; 2],
            crank: 0.,
            mark,
        }
    }
    fn update(&mut self, next: State, mark: bool) {
        let prev = self.state;
        let delta = next.anchor - prev.anchor;
        if delta.length_squared() > 4. {
            *self = Self::new(next, mark);
            return;
        }
        let heading = prev.yaw + 0.5 * wrap(next.yaw - prev.yaw);
        let travel = delta.x * heading.sin() - delta.z * heading.cos();
        let travel = if travel.abs() < 0.00001 { 0. } else { travel };
        for (i, spin) in self.wheels.iter_mut().enumerate() {
            *spin = if next.hp[i].is_some() && prev.hp[i].is_some() {
                wrap(*spin - travel / 0.25)
            } else {
                0.
            };
        }
        self.crank = match (prev.driver, next.driver) {
            (Some(a), Some(b)) if a.player_id == b.player_id => {
                wrap(self.crank - travel * TAU / 5.)
            }
            _ => 0.,
        };
        self.state = next;
        self.mark = mark;
    }
}

impl Actors {
    pub fn vehicle_count(&self) -> usize {
        self.fleet.len()
    }

    fn place(&mut self, id: u64, state: State) {
        if !state.anchor.is_finite() || !state.yaw.is_finite() {
            return;
        }
        self.fleet
            .entry(id)
            .and_modify(|c| c.update(state, self.mark))
            .or_insert_with(|| Cart::new(state, self.mark));
    }

    pub(super) fn vehicles(&mut self, frame: &Frame<'_>) {
        let Some(stream) = frame.world.online() else {
            return;
        };
        let Some(scene) = stream.scene() else { return };
        let prediction = stream.prediction().map(|p| p.sample());
        for row in scene.rows().vehicles() {
            let id = row.target.id;
            let mut state = State::from(row);
            if let Some(local) = prediction.filter(|s| s.vehicle_id() == id) {
                let offset = Vec3::from(frame.render_position) - Vec3::from(local.body.position);
                state.anchor = Vec3::from(local.state.pose.position()) + offset;
                state.yaw = local.state.pose.yaw();
                state.hp = local.durability();
            }
            self.place(id, state);
        }
    }
}
