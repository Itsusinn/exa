//! Short-lived cosmetic debris. The controller owns all evidence for an impact.
use super::Actors;
use crate::{Bounds, Projection};
use exa_client_runtime::controller::{Camera, Contact, Feedback};
use glam::{vec3 as v, Mat4, Quat, Vec3, Vec4};
use std::f32::consts::TAU;

#[cfg(test)]
mod tests;

pub(crate) const LIMIT: usize = 48;
const GRAVITY: f32 = 9.8;

#[derive(Clone, Copy)]
enum Burst {
    Impact,
    Place,
    Pickup,
}

struct Piece {
    start: Vec3,
    velocity: Vec3,
    angle: Quat,
    scale: Vec3,
    color: Vec3,
    age: f32,
    life: f32,
}

impl Piece {
    fn center(&self) -> Vec3 {
        self.start + self.velocity * self.age - Vec3::Y * (0.5 * GRAVITY * self.age * self.age)
    }
    fn pose(&self, eye: Vec3) -> (Mat4, Vec4) {
        let relative = self.center() - eye;
        let rotation = Quat::from_rotation_y(self.age * 7.5) * self.angle;
        let fade = super::motion::smooth((self.age / self.life - 0.48) / 0.52);
        (
            Mat4::from_scale_rotation_translation(self.scale, rotation, relative),
            self.color.extend(1. - fade),
        )
    }
}

fn srgb(hex: u32) -> Vec3 {
    let [_, r, g, b] = hex.to_be_bytes();
    v(r as f32, g as f32, b as f32) / 255.
}

fn tint(item: &str) -> Vec3 {
    srgb(match item {
        "exa:plank" | "exa:chest" => 0xa47750,
        "exa:dirt" | "exa:clay" => 0x926e53,
        "exa:snow" | "exa:ice" => 0xc7dce4,
        "exa:basalt" | "exa:coal_ore" => 0x464548,
        s if s.contains("wood") => 0xa47750,
        s if s.contains("leaves") || s == "exa:grass" => 0x728554,
        s if s.contains("sand") => 0xcebb89,
        _ => 0x90918d,
    })
}

#[derive(Default)]
pub(super) struct Debris {
    pieces: Vec<Piece>,
    sequence: u32,
    previous: Option<Vec3>,
}

impl Debris {
    pub fn reset(&mut self) {
        self.pieces.clear();
        self.previous = None;
        self.sequence = 0;
    }

    pub fn step(&mut self, feet: Vec3, dt: f32) {
        if self
            .previous
            .replace(feet)
            .is_none_or(|p| p.distance_squared(feet) > 4.)
        {
            self.pieces.clear();
        }
        self.pieces.retain_mut(|piece| {
            piece.age += dt;
            piece.age < piece.life
        });
    }

    fn burst(&mut self, origin: Vec3, tint: Vec3, count: usize, size: f32, kind: Burst) {
        if !origin.is_finite() {
            return;
        }
        let color = Vec3::from(crate::miniatures::linear_rgb(tint.to_array()));
        // A deterministic scatter for identical replays, independent of simulation randomness.
        let mut sample = || {
            self.sequence = self.sequence.wrapping_mul(1664525).wrapping_add(1013904223);
            (self.sequence >> 8) as f32 / 16777216.
        };
        for i in 0..count.min(LIMIT - self.pieces.len()) {
            let radial = Quat::from_rotation_y(TAU * i as f32 / count as f32) * Vec3::X;
            let (start, velocity) = match kind {
                Burst::Impact => (
                    origin,
                    v(
                        2.5 * sample() - 1.25,
                        0.65 + 1.35 * sample(),
                        2.5 * sample() - 1.25,
                    ),
                ),
                Burst::Pickup => (
                    origin + radial * 0.15,
                    Vec3::Y * (2.2 + i as f32 * 0.13) - radial * 0.48,
                ),
                Burst::Place => (origin + radial * 0.32, Vec3::Y * 0.67 + radial * 1.46),
            };
            self.pieces.push(Piece {
                start,
                velocity,
                color,
                angle: Quat::from_euler(
                    glam::EulerRot::YXZ,
                    sample() * TAU,
                    sample() * TAU,
                    sample() * TAU,
                ),
                scale: v(1., 0.68, 0.86) * size * (0.65 + sample() * 0.5),
                age: 0.,
                life: 0.25 + sample() * 0.21,
            });
        }
    }
}

impl Actors {
    /// Publish only this frame's aim. Consume confirmations even if motion was disabled mid-burst.
    pub fn interactions(
        &mut self,
        camera: Camera,
        aim: Option<exa_client_runtime::industry::BlockHint>,
        feedback: Feedback,
        motion: bool,
    ) {
        self.aim = aim.filter(|_| self.hand_visible());
        if motion {
            self.feedback(camera, feedback);
        } else {
            self.debris.reset();
        }
    }

    /// Supply observations once, after updating the camera and actor publication.
    pub fn feedback(&mut self, camera: Camera, feedback: Feedback) {
        if !self.hand_visible() {
            return;
        }
        if feedback.hurt {
            let orientation =
                Quat::from_rotation_y(-camera.view.yaw) * Quat::from_rotation_x(camera.view.pitch);
            self.debris.burst(
                Vec3::from(camera.eye) + orientation * v(0.19, -0.12, -0.46),
                srgb(0xa44735),
                5,
                0.018,
                Burst::Impact,
            );
        }
        let center = |cell: [i32; 3]| Vec3::from(cell.map(|n| n as f32)) + Vec3::splat(0.5);
        match feedback.contact {
            Some(Contact::Mine { cell, item }) => {
                self.debris
                    .burst(center(cell), tint(&item), 9, 0.079, Burst::Impact)
            }
            Some(Contact::Place { cell, item }) => self.debris.burst(
                center(cell) + Vec3::Y * 0.52,
                tint(&item).lerp(Vec3::ONE, 0.2),
                5,
                0.041,
                Burst::Place,
            ),
            Some(Contact::Pickup { position }) => self.debris.burst(
                Vec3::from(position) + Vec3::Y * 0.25,
                srgb(0xe5b562),
                5,
                0.032,
                Burst::Pickup,
            ),
            None => (),
        }
    }

    pub fn particle_count(&self) -> usize {
        self.debris.pieces.len()
    }

    /// Within the translucent particle pass, sort far to near along the view direction.
    pub fn visit_particles(&self, p: &Projection, mut visit: impl FnMut(Mat4, Vec4)) {
        if self.debris.pieces.is_empty() {
            return;
        }
        let mut visible = [(0f32, 0usize); LIMIT];
        let mut n = 0;
        for (i, piece) in self.debris.pieces.iter().enumerate() {
            let c = piece.center();
            let r = Vec3::splat(0.5 * piece.scale.length());
            if p.intersects(Bounds {
                min: c - r,
                max: c + r,
            }) {
                visible[n] = (p.clip_from_relative.row(3).dot((c - p.eye).extend(1.)), i);
                n += 1;
            }
        }
        visible[..n].sort_unstable_by(|a, b| b.0.total_cmp(&a.0).then(a.1.cmp(&b.1)));
        for &(_, i) in &visible[..n] {
            let (pose, color) = self.debris.pieces[i].pose(p.eye);
            visit(pose, color);
        }
    }
}
