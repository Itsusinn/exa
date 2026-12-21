//! Seated driver. The controls own both hand and foot targets.
use super::super::{
    wardrobe::{self, block},
    Mesh, Rig,
};
use super::{render::THROW, wrap, Driver};
use glam::{vec3, Mat3, Mat4, Vec3};
use std::f32::consts::PI;

pub(super) const JOINTS: usize = 13;
pub(super) const ANKLE: Vec3 = vec3(0., 0.10, 0.025);

pub(super) fn mesh(index: usize) -> Mesh {
    let mut m = Mesh::default();
    match index {
        0 => {
            wardrobe::torso(&mut m, false);
            block(&mut m, [0., 65., -1.], [44., 10., 38.], 0xa34c2d);
            block(&mut m, [0., 67., -2.], [45., 6., 39.], 0xeea43e);
            block(&mut m, [-6., 58., -18.], [10., 10., 6.], 0xeea43e);
            block(&mut m, [0., 37., 22.], [36., 39., 6.], 0x79533a);
        }
        1..=7 => return Rig::Worker.mesh(index),
        8 | 9 => {
            block(&mut m, [0., -7., 0.], [16., 19., 17.], 0x394953);
            block(&mut m, [0., -18., 0.], [16.5, 15., 17.5], 0x503526);
            block(&mut m, [0., -12., 0.], [17., 5., 18.], 0x79533a);
        }
        10 | 11 => {
            block(&mut m, [0., -1., -2.], [17., 9., 21.], 0x503526);
            block(&mut m, [0., -6., -2.], [18., 4., 23.], 0x292323);
            block(&mut m, [0., -1., -12.], [16., 6., 4.], 0x354555);
        }
        12 => block(&mut m, [0., 47., 0.], [42., 15., 29.], 0x394953),
        _ => unreachable!(),
    }
    m
}

fn bend(start: Vec3, end: Vec3, a: f32, b: f32, pole: Vec3) -> Vec3 {
    let d = start.distance(end);
    let axis = (end - start) / d;
    let along = (a * a - b * b + d * d) / (2. * d);
    let forward = (pole - axis * pole.dot(axis)).normalize();
    start + axis * along + forward * (a * a - along * along).max(0.).sqrt()
}

fn link(start: Vec3, end: Vec3) -> Mat4 {
    let y = (start - end).normalize();
    let x = (Vec3::X - y * y.x).normalize();
    Mat4::from_translation(start) * Mat4::from_mat3(Mat3::from_cols(x, y, x.cross(y)))
}

pub(super) fn pose(driver: Driver, yaw: f32, pedals: [Vec3; 2]) -> [Mat4; JOINTS] {
    let mut out = [Mat4::IDENTITY; JOINTS];
    let torso = Mat4::from_translation(vec3(0., 0.52, -0.045)) * Mat4::from_rotation_x(-0.17);
    out[0] = torso;
    let turn = wrap(driver.yaw - yaw);
    let t = ((turn.abs() - 1.8) / (PI - 1.8)).clamp(0., 1.);
    let relative = turn.clamp(-0.85, 0.85) * (1. - t * t * (3. - 2. * t));
    out[1] = Mat4::from_translation(torso.transform_point3(Vec3::Y * 0.68))
        * Mat4::from_rotation_y(-relative)
        * Mat4::from_rotation_x(driver.pitch.clamp(-0.26, 0.24));
    for (i, side) in [-1., 1.].into_iter().enumerate() {
        let shoulder = torso.transform_point3(vec3(0.32 * side, 0.64, 0.));
        let grip = vec3(0.26 * side, 0.83, -0.42);
        let elbow = bend(shoulder, grip, 0.32, 0.29, vec3(0.5 * side, 0., 1.));
        out[2 + i] = link(shoulder, elbow);
        out[6 + i] = link(elbow, grip);
        let hip = vec3(THROW.x * side, 0.54, -0.045);
        let ankle = pedals[i] + ANKLE;
        let knee = bend(hip, ankle, 0.29, 0.25, Vec3::NEG_Z);
        out[4 + i] = link(hip, knee);
        out[8 + i] = link(knee, ankle);
        out[10 + i] = Mat4::from_translation(ankle);
    }
    out
}
