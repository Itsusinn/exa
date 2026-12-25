//! R6 industrial display fixture. Local metres, Y up, clockwise triangle fronts.
//! Load through Dataset::load_gallery before submitting to either renderer.
use crate::{dataset::bounded, Dataset};
use anyhow::{ensure, Context, Result};
use exa_protocol::EquipmentKind;
use exa_render_replay::{Coverage, Key, Motion, Pose};
use ring::digest;
use serde::Deserialize;
use std::path::Path;

const KINDS: [(u8, EquipmentKind); 6] = [
    (0, EquipmentKind::Tank),
    (4, EquipmentKind::Vessel),
    (5, EquipmentKind::HeatExchanger),
    (9, EquipmentKind::Condenser),
    (10, EquipmentKind::Reboiler),
    (2, EquipmentKind::Pump),
];
const FEET: [f32; 3] = [64.5, 110., 32.5];
const KEY: Key = Key {
    tick: 128,
    motion: Motion::Cut,
    pose: Pose {
        eye: [64.5, 111.58, 32.5],
        yaw: 0.,
        pitch: -0.3,
        fov_y_deg: 72.,
    },
};

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Gallery {
    version: u32,
    pub capture_id: String,
    pub key: Key,
    pub feet: [f32; 3],
    pub v5_enabled: bool,
    pub surface_detail: bool,
    front_face: String,
    pub meshes: [Mesh; 6],
    pub instances: [Instance; 24],
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Instance {
    pub mesh: usize,
    /// Identity basis. Add once to the corresponding mesh positions.
    pub translation: [f32; 3],
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Mesh {
    /// R6 presentation kind, not a protocol ordinal.
    pub kind: u8,
    pub surfaces: Vec<Surface>,
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Surface {
    pub material: Material,
    pub positions: Vec<[f32; 3]>,
    pub normals: Vec<[f32; 3]>,
    /// Empty if absent.
    pub uv: Vec<[f32; 2]>,
    /// Empty means draw the positions in order, without an index buffer.
    pub indices: Vec<u32>,
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Material {
    pub name: String,
    pub albedo_linear: [f32; 4],
    pub metallic: f32,
    pub roughness: f32,
}

impl Dataset {
    /// Verify both files from one local export against this capture.
    pub fn load_gallery(&self, dir: impl AsRef<Path>) -> Result<Gallery> {
        let dir = dir.as_ref();
        let bytes = bounded(&dir.join("gallery.json"), 12 << 20)?;
        let expected = bounded(&dir.join("gallery.json.sha256"), 64)?;
        let sample = self
            .index()
            .samples
            .get(KEY.tick as usize)
            .context("missing gallery checkpoint")?;
        ensure!(
            sample.name == "gallery"
                && sample.require == Some(Coverage::Near)
                && sample.state.feet == FEET
                && sample.key == KEY,
            "unexpected A2 gallery checkpoint"
        );
        Gallery::decode(&bytes, &expected, &self.replay().recording().snapshot.id)
    }
}

impl Gallery {
    fn decode(bytes: &[u8], expected: &[u8], capture_id: &str) -> Result<Self> {
        let hash: String = digest::digest(&digest::SHA256, bytes)
            .as_ref()
            .iter()
            .map(|x| format!("{x:02x}"))
            .collect();
        ensure!(hash.as_bytes() == expected, "gallery digest mismatch");
        let gallery: Self = serde_json::from_slice(bytes)?;
        gallery.validate(capture_id)?;
        Ok(gallery)
    }

    fn validate(&self, capture_id: &str) -> Result<()> {
        ensure!(
            self.version == 1 && self.front_face == "cw" && self.surface_detail,
            "unsupported gallery format or detail settings"
        );
        ensure!(
            self.capture_id == capture_id && self.key == KEY && self.feet == FEET,
            "wrong capture or camera"
        );
        for (mesh, (kind, device)) in self.meshes.iter().zip(KINDS) {
            ensure!(
                mesh.kind == kind && (1..=16).contains(&mesh.surfaces.len()),
                "bad mesh {kind}"
            );
            for (i, surface) in mesh.surfaces.iter().enumerate() {
                surface
                    .validate(device)
                    .with_context(|| format!("kind {kind}, surface {i}"))?;
            }
        }
        for (i, instance) in self.instances.iter().enumerate() {
            let col = i % 6;
            let row = (i / 6) as f32;
            let [x, y, z] = FEET;
            let translation = [
                x + col as f32 * 3. - 8.5,
                y - 1. + row * 1.5,
                z - 8. - row * 4.,
            ];
            ensure!(
                instance.mesh == col && instance.translation == translation,
                "bad instance {i}"
            );
        }
        Ok(())
    }
}

#[cfg(test)]
mod tests;

impl Surface {
    fn references(&self) -> usize {
        if self.indices.is_empty() {
            self.positions.len()
        } else {
            self.indices.len()
        }
    }

    /// Triples of zero-based indices into this surface, including unindexed draws.
    pub fn triangles(&self) -> impl ExactSizeIterator<Item = [usize; 3]> + '_ {
        (0..self.references() / 3).map(|i| {
            let first = i * 3;
            if self.indices.is_empty() {
                [first, first + 1, first + 2]
            } else {
                std::array::from_fn(|j| self.indices[first + j] as usize)
            }
        })
    }

    fn validate(&self, device: EquipmentKind) -> Result<()> {
        let m = &self.material;
        ensure!(
            (1..=64).contains(&m.name.len())
                && !m.name.trim().is_empty()
                && !m.name.chars().any(char::is_control)
                && m.albedo_linear[3] == 1.
                && m.albedo_linear
                    .into_iter()
                    .chain([m.metallic, m.roughness])
                    .all(|v| (0.0..=1.).contains(&v)),
            "invalid material"
        );
        let n = self.positions.len();
        ensure!(
            (3..=16384).contains(&n)
                && self.normals.len() == n
                && (self.uv.is_empty() || self.uv.len() == n)
                && self.references() <= 65536
                && self.references().is_multiple_of(3),
            "invalid attribute or triangle count"
        );
        // Match the 1 mm tolerance of tests/industry_models.gd for R6 fittings.
        let size = device.size();
        ensure!(
            self.positions
                .iter()
                .all(|p| (0..3).all(|i| (-0.001..=size[i] as f32 + 0.001).contains(&p[i])))
                && self.uv.iter().flatten().all(|v| v.abs() <= 16.),
            "invalid local position or UV"
        );
        for &[x, y, z] in &self.normals {
            ensure!(
                (x * x + y * y + z * z - 1.).abs() < 0.001,
                "invalid unit normal"
            );
        }
        for triangle in self.triangles() {
            ensure!(triangle.iter().all(|&i| i < n), "bad vertex index");
            let [a, b, c] = triangle.map(|i| self.positions[i]);
            let [x, y, z] = std::array::from_fn(|i| b[i] - a[i]);
            let [u, v, w] = std::array::from_fn(|i| c[i] - a[i]);
            let cross = [y * w - z * v, z * u - x * w, x * v - y * u];
            // Godot's clockwise front has a negative dot with the outward normals.
            let mut dot = 0.;
            for i in triangle {
                dot += (0..3).map(|k| cross[k] * self.normals[i][k]).sum::<f32>();
            }
            ensure!(dot < 0., "degenerate triangle or inverted winding");
        }
        Ok(())
    }
}
