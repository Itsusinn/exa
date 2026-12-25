//! Camera-relative view model. Movement affects presentation only.
use super::Actors;
use crate::miniatures::{self, Model};
use exa_native_client::{controller::Gesture, Frame};
use glam::{vec3, EulerRot, Mat4, Quat, Vec3};

#[cfg(any(test, feature = "gpu"))]
mod glove;
#[cfg(any(test, feature = "gpu"))]
pub(crate) use glove::Glove;
mod motion;
#[cfg(test)]
mod tests;

const HEEL: Vec3 = vec3(0.21, -0.12, 0.32);
fn rotation(degrees: Vec3) -> Quat {
    let [x, y, z] = degrees.to_array().map(f32::to_radians);
    Quat::from_euler(EulerRot::YXZ, y, x, z)
}

#[derive(Default)]
pub(crate) struct Hand {
    previous: Option<Vec3>,
    motion: motion::Motion,
    model: Option<&'static Model>,
    joints: [Mat4; 2],
}

impl Hand {
    pub(super) fn step(
        &mut self,
        frame: &Frame<'_>,
        dt: f32,
        detailed: bool,
        gesture: Option<Gesture>,
    ) {
        let world = frame.world;
        let inv = &world.inventory;
        let slot = usize::from(inv.selected);
        let model = inv
            .slots
            .get(slot)
            .filter(|_| slot < 9)
            .and_then(Option::as_ref)
            .filter(|row| row.quantity > 0)
            .and_then(|row| miniatures::held(&row.item_id, true));
        let current = Vec3::from(frame.render_position);
        let travel = self
            .previous
            .replace(current)
            .map(|prev| current - prev)
            .filter(|delta| delta.length_squared() <= 4.);
        if travel.is_none() {
            self.motion = motion::Motion::default();
        } else if self.model.map(|m| m.key) != model.map(|m| m.key) {
            self.motion.equip();
        }
        self.model = model;
        self.motion.step(
            dt,
            travel.unwrap_or_default(),
            world.body.grounded,
            world.flying,
            gesture.filter(|_| travel.is_some() && !frame.demo),
            detailed,
        );
        self.joints = self.motion.joints(detailed);
    }
}

impl Actors {
    pub fn hand_visible(&self) -> bool {
        self.hand.previous.is_some()
    }
    pub fn held_item(&self) -> Option<miniatures::Key> {
        self.hand.model.map(|m| m.key)
    }
    pub fn gesture(&self) -> Option<Gesture> {
        self.hand.motion.action
    }
}

#[cfg(any(test, feature = "gpu"))]
pub(crate) struct Assembly {
    pub glove: Glove,
    pub wrist: Mat4,
    pub sleeve: Mat4,
    pub item: Option<(&'static Model, Mat4)>,
    pub detailed: bool,
}

#[cfg(any(test, feature = "gpu"))]
impl Actors {
    pub(crate) fn assembly(
        &self,
        camera: exa_native_client::controller::Camera,
        [w, h]: [u32; 2],
    ) -> Option<Assembly> {
        self.hand.previous?;
        let detailed = self.articulated;
        let width = (w as f32 / h as f32).min(1.70);
        let depth = 0.099;
        let height = depth * (camera.fov_degrees.to_radians() * 0.5).tan();
        let wide = motion::smooth(1., 1.45, width);
        let unit = height
            * 0.225
            * width.min(1.)
            // Leave room for a full crowbar swing even with the simpler glove.
            * (0.87 + 0.13 * wide);
        let position = vec3(
            height * width * if detailed { 0.66 } else { 0.68 - 0.07 * wide },
            -height * 0.54,
            -depth,
        );
        let view =
            Mat4::from_rotation_y(-camera.view.yaw) * Mat4::from_rotation_x(camera.view.pitch);
        let root = view
            * Mat4::from_scale_rotation_translation(
                vec3(unit, unit, 0.012),
                Quat::IDENTITY,
                position,
            );
        let [wrist, sleeve] = self.hand.joints.map(|j| root * j);
        let glove = match self.hand.model {
            None => Glove::Relaxed,
            Some(m) if m.grip.is_some() => Glove::Grip,
            _ => Glove::Support,
        };
        let item = self
            .hand
            .model
            .and_then(|m| m.wrist(detailed).map(|at| (m, wrist * at)));
        Some(Assembly {
            glove,
            wrist,
            sleeve,
            item,
            detailed,
        })
    }
}
