//! Use shared assembly ports and bounds. Outlines do not affect picking or placement.
use super::*;
use glam::Quat;
use std::f32::consts::TAU;

pub(super) fn guides(
    rows: &mut Vec<Entry>,
    at: Vec3,
    shape: &Shape,
    size: Option<Vec3>,
    valid: bool,
) {
    let color = if valid {
        [0.254, 0.597, 0.423, 1.]
    } else {
        [0.956, 0.319, 0.231, 1.]
    };
    let mut line = |a: Vec3, b: Vec3, width: f32| {
        let axis = b - a;
        let frame = Mat3::from_quat(Quat::from_rotation_arc(Vec3::X, axis.normalize()));
        let basis = frame * Mat3::from_diagonal(Vec3::new(axis.length(), width, width));
        let mut row = transform(at, (a + b) * 0.5, basis, basis.inverse().transpose(), color);
        row[0][3] = 0.6;
        rows.push((Mesh::Block, row));
    };
    if let Some(s) = size {
        let base = Vec3::Y * 0.022;
        let x = Vec3::X * s.x;
        let z = Vec3::Z * s.z;
        let rise = Vec3::Y * s.y - base;
        let corners = [base, base + x, base + x + z, base + z];
        for i in 0..4 {
            let a = corners[i];
            let b = corners[(i + 1) % 4];
            let tick = (b - a).normalize() * 0.2;
            line(a, b, 0.03);
            line(a, a + rise, 0.016);
            line(a + rise, a + rise + tick, 0.022);
            line(b + rise, b + rise - tick, 0.022);
        }
        if !valid {
            line(base, base + x + z, 0.022);
            line(base + x, base + z, 0.022);
        }
    }
    for port in shape.ports() {
        let n = Vec3::from_array(port.normal.map(|v| v as f32));
        let p = port.position();
        let radial = n.any_orthonormal_vector();
        let point = |i: usize, count: usize| {
            Quat::from_axis_angle(n, TAU * i as f32 / count as f32) * radial
        };
        let center = if size.is_some() {
            line(p, p + n * 0.16, 0.024);
            p + n * 0.013
        } else {
            for i in 0..4 {
                let offset = point(i, 4) * 0.135;
                line(p + offset, Vec3::splat(0.5) + offset, 0.016);
            }
            p - n * 0.02
        };
        let sides = if valid { 16 } else { 4 };
        for i in 0..sides {
            line(
                center + point(i, sides) * 0.16,
                center + point(i + 1, sides) * 0.16,
                0.022,
            );
        }
    }
}
