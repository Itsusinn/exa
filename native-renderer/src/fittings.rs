//! Use assembly-local coordinates for fittings and world coordinates for route anchors.
use crate::{
    facility::{Ghost, Instance, Leads, Trail},
    machinery::{Mesh, Model, Mount, WIRE_DIRECTIONS},
};
use anyhow::{ensure, Result};
use glam::{vec3 as v, Mat3, Vec3};
use std::f32::consts::{FRAC_PI_2, FRAC_PI_4, PI};
mod panel;
#[cfg(test)]
mod tests;

#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub enum Group {
    Arrow,
    Wire,
    Instrument,
    Start,
    Target,
}
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Part {
    pub group: Group,
    pub mesh: Mesh,
    pub offset: Vec3,
    pub basis: Mat3,
    pub normal_matrix: Mat3,
    pub color: [f32; 4],
    pub emissive: f32,
}
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub enum Role {
    Tag,
    Quantity,
    Volume,
    Pressure,
    Range,
    Control,
    Flow,
}
/// Centre on local +Z and scale uniformly to max_width during layout.
#[derive(Clone, Debug)]
pub struct Label {
    pub role: Role,
    pub offset: Vec3,
    pub basis: Mat3,
    pub height: f32,
    pub max_width: f32,
    pub color: [f32; 4],
    pub text: String,
}
#[derive(Default)]
pub struct Visual {
    pub parts: Vec<Part>,
    pub labels: Vec<Label>,
}

type Color = [f32; 4];
fn linear(rgb: [f32; 3]) -> Color {
    let [r, g, b] = rgb.map(|x| {
        if x <= 0.04045 {
            x / 12.92
        } else {
            ((x + 0.055) / 1.055).powf(2.4)
        }
    });
    [r, g, b, 1.]
}
fn paint(rgb: u32) -> Color {
    linear([16, 8, 0].map(|s| ((rgb >> s) & 255u32) as f32 / 255.))
}

impl Visual {
    fn add(
        &mut self,
        group: Group,
        mesh: Mesh,
        offset: Vec3,
        basis: Mat3,
        color: Color,
        emissive: f32,
    ) {
        self.parts.push(Part {
            group,
            mesh,
            offset,
            basis,
            normal_matrix: basis.inverse().transpose(),
            color,
            emissive,
        });
    }
    fn checked(self) -> Result<Self> {
        ensure!(
            self.parts.iter().all(|p| p.offset.is_finite()
                && p.basis.is_finite()
                && p.basis.determinant() > 0.
                && p.normal_matrix.is_finite()),
            "invalid industrial fitting transform"
        );
        Ok(self)
    }
}
pub fn device(model: &Model, instance: &Instance, v5: bool) -> Result<Visual> {
    project(
        model,
        instance.pump_reversed,
        instance.leads,
        v5,
        Some((instance.device(), instance.instruments())),
    )
}
fn project(
    model: &Model,
    reversed: Option<bool>,
    leads: Leads,
    v5: bool,
    reading: Option<(
        &exa_protocol::Equipment,
        exa_native_client::inspection::Instruments<'_>,
    )>,
) -> Result<Visual> {
    let mut out = fittings(model, reversed, leads, v5)?;
    if let (Some(mount), Some((d, r))) = (model.instrument.as_ref().filter(|_| v5), reading) {
        panel::draw(&mut out, mount, d, r)?;
    }
    out.checked()
}
/// Previews have no meters. Neighbouring installed pumps use default V5 clearance.
pub fn preview(model: &Model, ghost: &Ghost) -> Result<Visual> {
    preview_with_v5(model, ghost, true)
}

/// Previews lack readings. Apply the same meter clearance to preview and installed cables.
pub fn preview_with_v5(model: &Model, ghost: &Ghost, v5: bool) -> Result<Visual> {
    project(model, ghost.pump_reversed, ghost.leads, v5, None)
}
fn fittings(model: &Model, reversed: Option<bool>, leads: Leads, v5: bool) -> Result<Visual> {
    let mut out = Visual::default();
    ensure!(
        model.pump_basis.is_some() == reversed.is_some(),
        "pump direction incompatible with model"
    );
    if let (Some(mut frame), Some(reverse)) = (model.pump_basis, reversed) {
        if reverse {
            frame.x_axis = -frame.x_axis;
            frame.y_axis = -frame.y_axis;
        }
        arrows(&mut out, frame);
    }
    // Preview endpoints can temporarily own cross-cell connections.
    let center = model.junction.unwrap_or(Vec3::splat(0.5));
    for (i, axis) in WIRE_DIRECTIONS.into_iter().enumerate() {
        let bit = 1 << i;
        if leads.faces & bit != 0 {
            wire(&mut out, center, axis, v5 && leads.clearance & bit != 0);
        }
    }
    Ok(out)
}

// Two layers per face around the pump. Extend the centre to the tail and taper both wings to the tip.
fn arrows(out: &mut Visual, frame: Mat3) {
    let dark = linear([0.055, 0.065, 0.055]);
    let yellow = linear([1., 0.82, 0.24]);
    for side in 0..4 {
        let angle = FRAC_PI_4 + side as f32 * FRAC_PI_2;
        for (radius, tail, shoulder, tip, shaft, head, color) in [
            (0.292, -0.202, 0.032, 0.212, 0.15, 0.36, dark),
            (0.295, -0.19, 0.04, 0.195, 0.105, 0.29, yellow),
        ] {
            for i in -4i32..=4 {
                let j = i.abs() as f32;
                let (start, width, delta) = if j <= 1. {
                    (tail, shaft / 1.5, j * shaft / 1.5)
                } else {
                    let w = (head - shaft) / 3.;
                    (shoulder, w, shaft + (j - 1.5) * w)
                };
                let end = tip - (tip - shoulder) * delta / head;
                let (s, c) = (angle + i.signum() as f32 * delta).sin_cos();
                let radial = v(0., c, s);
                let size = v(end - start, 0.001, radius * width * 1.01);
                out.add(
                    Group::Arrow,
                    Mesh::Block,
                    Vec3::splat(0.5) + frame * (radial * radius + Vec3::X * ((start + end) * 0.5)),
                    frame
                        * Mat3::from_cols(Vec3::X, radial, Vec3::X.cross(radial))
                        * Mat3::from_diagonal(size),
                    color,
                    1.,
                );
            }
        }
    }
}

fn wire(out: &mut Visual, center: Vec3, axis: Vec3, clearance: bool) {
    let graphite = [0.075, 0.105, 0.12, 1.];
    let copper = [0.7529422, 0.26225066, 0.08865559, 1.];
    let mut disc = |at, dir: Vec3, radius: f32, depth: f32, color| {
        let x = dir.any_orthonormal_vector();
        out.add(
            Group::Wire,
            Mesh::Cylinder(12),
            at,
            Mat3::from_cols(x * radius, dir * depth, x.cross(dir) * radius),
            color,
            0.,
        );
    };
    if clearance {
        let start = center + axis * 0.29;
        let elbow = center + axis * 0.51 - Vec3::Y * 0.19;
        let slope = elbow - start;
        disc(center + axis * 0.257, axis, 0.059, 0.106, graphite);
        disc(center + axis * 0.27, axis, 0.061, 0.018, copper);
        disc(
            (start + elbow) * 0.5,
            slope.normalize(),
            0.043,
            slope.length() + 0.036,
            graphite,
        );
        disc(elbow + axis * 0.163, axis, 0.043, 0.374, graphite);
        disc(elbow + axis * 0.18, axis, 0.052, 0.066, graphite);
        disc(elbow + axis * 0.16, axis, 0.054, 0.016, copper);
    } else {
        let mid = center + axis * 0.5;
        disc(mid, axis, 0.043, 0.76, graphite);
        for sign in [-1., 1.] {
            disc(mid + axis * (0.217 * sign), axis, 0.059, 0.09, graphite);
            disc(mid + axis * (0.184 * sign), axis, 0.061, 0.018, copper);
        }
    }
}

pub fn markers(trail: &Trail) -> Result<Vec<Part>> {
    let mut out = Visual::default();
    for (anchor, group, sides, color) in [
        (&trail.start, Group::Start, 4, paint(0xe2b772)),
        (&trail.target, Group::Target, 24, paint(0xf1f0e9)),
    ] {
        let Some(a) = anchor else { continue };
        let center = Vec3::from_array(a.position);
        let normal = Vec3::from_array(a.normal.map(|n| n as f32));
        ensure!(
            WIRE_DIRECTIONS.contains(&normal),
            "invalid route anchor orientation"
        );
        let x = glam::Quat::from_rotation_arc(Vec3::Z, normal) * Vec3::NEG_X;
        let y = normal.cross(x);
        let half = PI / sides as f32;
        for i in 0..sides {
            let (s, c) = (half * (2 * i + 1) as f32).sin_cos();
            let radial = x * c + y * s;
            out.add(
                group,
                Mesh::Block,
                center + radial * (0.245 * half.cos()),
                Mat3::from_cols(
                    radial * 0.022,
                    normal.cross(radial) * (0.49 * half.sin() + 0.002),
                    normal * 0.022,
                ),
                color,
                1.,
            );
        }
    }
    Ok(out.checked()?.parts)
}
