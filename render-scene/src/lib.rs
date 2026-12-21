//! Read-only R10 workload. A batch describes one atomic host handoff, never a GPU receipt.
mod check;
mod schedule;
#[cfg(test)]
mod tests;
use anyhow::{ensure, Context, Result};
use ring::digest;
use serde::{Deserialize, Serialize};
use std::{fs::File, io::Read, path::Path};

pub const LEGACY_VERSION: u32 = 1;
pub const VERSION: u32 = 2;
pub const LIMIT: usize = 32;
pub const MAX_BYTES: usize = 1536 << 20;
pub const MAX_JSON: usize = 16 << 20;

// Legacy packages omit these fields entirely. Explicit null is never a value.
fn present<'de, T: Deserialize<'de>, D: serde::Deserializer<'de>>(
    d: D,
) -> Result<Option<T>, D::Error> {
    T::deserialize(d).map(Some)
}

#[derive(Serialize, Deserialize, Debug)]
#[serde(deny_unknown_fields)]
pub struct ReplaySource {
    pub a2_version: u32,
    pub protocol: u32,
    pub collector_sha256: String,
    pub sim_tick: String,
    pub clock_tick: String,
}

#[derive(Serialize, Deserialize, Debug)]
#[serde(deny_unknown_fields)]
pub struct Manifest {
    pub version: u32,
    #[serde(
        default,
        skip_serializing_if = "Option::is_none",
        deserialize_with = "present"
    )]
    pub source: Option<ReplaySource>,
    pub capture: String,
    pub gallery_sha256: String,
    pub viewport: [u32; 2],
    pub clip: [f32; 2],
    pub hz: u32,
    pub front: String,
    pub geometry_bytes: usize,
    pub geometry_sha256: String,
    pub surfaces: Vec<Surface>,
    pub resources: Vec<Resource>,
    pub frames: Vec<Frame>,
    pub close: Vec<usize>,
}
#[derive(Serialize, Deserialize, Debug)]
#[serde(deny_unknown_fields)]
pub struct Frame {
    pub tick: u32,
    pub logical_ms: u32,
    pub sim_tick: String,
    pub clock_tick: String,
    pub authority_tick: String,
    pub clock_sync: String,
    /// Last published WorldFrame, independent of the compressed replay timeline.
    #[serde(
        default,
        skip_serializing_if = "Option::is_none",
        deserialize_with = "present"
    )]
    pub frame_tick: Option<String>,
    pub terrain_revision: String,
    pub name: String,
    pub eye: [f32; 3],
    pub yaw: f32,
    pub pitch: f32,
    pub fov_y_deg: f32,
    pub cut: bool,
    pub center: [i32; 2],
    pub session: u32,
    pub replay_epoch: u32,
    pub network_epoch: u32,
    pub gate: Option<Level>,
    pub edit: Option<Edit>,
    pub batches: Vec<Batch>,
}
#[derive(Serialize, Deserialize, Debug, PartialEq)]
#[serde(deny_unknown_fields)]
pub struct Edit {
    pub voxel: [i32; 3],
    pub before: u8,
    pub after: u8,
}
#[derive(Serialize, Deserialize, Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord)]
#[serde(rename_all = "snake_case")]
pub enum Level {
    Near,
    Guard,
    Full,
}

#[derive(Serialize, Deserialize, Debug)]
#[serde(deny_unknown_fields)]
pub struct Batch {
    pub upload: Vec<usize>,
    pub visible: Vec<usize>,
    pub fallback: Vec<usize>,
    pub release: Vec<usize>,
    pub coverage: Coverage,
    pub upload_triangles: usize,
    pub visible_triangles: usize,
}
impl Batch {
    /// The host supplies successful transfers for this batch only, including empty meshes.
    /// Do not switch the draw list on a partial, stale or duplicate callback.
    pub fn accepts(&self, completed: &[usize]) -> bool {
        completed.len() == self.upload.len() && self.upload.iter().all(|id| completed.contains(id))
    }
}
#[derive(Serialize, Deserialize, Debug, Default, Clone)]
#[serde(deny_unknown_fields)]
pub struct Coverage {
    pub level: Option<Level>,
    pub near_total: usize,
    pub near_current: usize,
    pub guard_total: usize,
    pub guard_current: usize,
    pub roots_total: usize,
    pub roots_covered: usize,
    pub columns_total: usize,
    pub covered_columns: usize,
    pub wanted: usize,
    pub received: usize,
    pub uploaded: usize,
    pub outdated: usize,
    pub staged: usize,
    pub nodes: usize,
    pub vertices: usize,
    pub fallback_sections: usize,
    pub fallback_vertices: usize,
    pub expired: usize,
}
#[derive(Serialize, Deserialize, Debug)]
#[serde(deny_unknown_fields)]
pub struct Resource {
    pub session: u32,
    pub network_epoch: u32,
    pub key: Key,
    pub surfaces: Vec<usize>,
}
#[derive(Serialize, Deserialize, Debug)]
#[serde(tag = "kind", rename_all = "snake_case", deny_unknown_fields)]
pub enum Key {
    Near {
        origin: [i32; 3],
        serial: String,
    },
    Far {
        origin: [i32; 2],
        stride: u8,
        effective_stride: u16,
        revision: String,
        mesh_revision: String,
    },
    Gallery {
        device: u8,
        translations: [[f32; 3]; 4],
    },
}
#[derive(Serialize, Deserialize, Debug)]
#[serde(deny_unknown_fields)]
pub struct Surface {
    pub offset: usize,
    pub vertices: usize,
    pub indices: usize,
    pub material: Material,
}
#[derive(Serialize, Deserialize, Debug)]
#[serde(tag = "kind", rename_all = "snake_case", deny_unknown_fields)]
pub enum Material {
    Solid,
    Water,
    Industrial {
        name: String,
        albedo_linear: [f32; 4],
        metallic: f32,
        roughness: f32,
    },
}
/// Little-endian attribute planes, ready for separate vertex buffers. Indices are surface-local.
pub struct Planes<'a> {
    pub positions: &'a [u8],
    pub normals: &'a [u8],
    pub uv: &'a [u8],
    pub colors: &'a [u8],
    pub uv2: &'a [u8],
    pub indices: &'a [u8],
}
impl Surface {
    pub fn byte_len(&self) -> Option<usize> {
        let stride = if matches!(self.material, Material::Industrial { .. }) {
            32
        } else {
            56
        };
        self.vertices
            .checked_mul(stride)?
            .checked_add(self.indices.checked_mul(4)?)
    }
    fn bytes<'a>(&self, data: &'a [u8]) -> Option<&'a [u8]> {
        data.get(self.offset..self.offset.checked_add(self.byte_len()?)?)
    }
    fn planes<'a>(&self, data: &'a [u8]) -> Option<Planes<'a>> {
        let mut rest = self.bytes(data)?;
        let n = self.vertices;
        let terrain = if matches!(self.material, Material::Industrial { .. }) {
            0
        } else {
            n
        };
        let mut next = |len| {
            let (a, b) = rest.split_at(len);
            rest = b;
            a
        };
        Some(Planes {
            positions: next(12 * n),
            normals: next(12 * n),
            uv: next(8 * n),
            colors: next(16 * terrain),
            uv2: next(8 * terrain),
            indices: rest,
        })
    }
}
impl Manifest {
    pub fn triangles(&self, id: usize) -> Option<usize> {
        let resource = self.resources.get(id)?;
        resource.surfaces.iter().try_fold(0usize, |sum, &s| {
            sum.checked_add(self.surfaces.get(s)?.indices / 3)
        })
    }
    pub fn count(&self, ids: &[usize], instanced: bool) -> Result<usize> {
        let mut total = 0usize;
        for &id in ids {
            let n = self.triangles(id).context("invalid geometry reference")?;
            let copies = if instanced && matches!(self.resources[id].key, Key::Gallery { .. }) {
                4
            } else {
                1
            };
            total = total
                .checked_add(n.checked_mul(copies).context("instance overflow")?)
                .context("triangle overflow")?;
        }
        Ok(total)
    }
}

pub struct Package {
    manifest: Manifest,
    data: Vec<u8>,
    fingerprint: String,
}
impl Package {
    /// Verify both hashes, the entire schedule and all geometry before exposing any slices.
    pub fn open(dir: impl AsRef<Path>) -> Result<Self> {
        Self::load(dir.as_ref(), None)
    }

    /// Require the full scene.json SHA-256 from an independent comparison baseline.
    pub fn open_expected(dir: impl AsRef<Path>, expected: &str) -> Result<Self> {
        ensure!(valid_digest(expected), "invalid scene fingerprint");
        Self::load(dir.as_ref(), Some(expected))
    }

    fn load(dir: &Path, expected: Option<&str>) -> Result<Self> {
        let json = read(&dir.join("scene.json"), MAX_JSON)?;
        let fingerprint = sha256(&json);
        ensure!(
            expected.is_none_or(|s| s == fingerprint),
            "unexpected scene fingerprint {fingerprint}"
        );
        ensure!(
            read(&dir.join("scene.sha256"), 64)? == fingerprint.as_bytes(),
            "manifest digest mismatch"
        );
        let manifest: Manifest = serde_json::from_slice(&json)?;
        manifest.check_header()?;
        let data = read(&dir.join("geometry.bin"), manifest.geometry_bytes)?;
        ensure!(
            data.len() == manifest.geometry_bytes && sha256(&data) == manifest.geometry_sha256,
            "geometry digest mismatch"
        );
        manifest.validate(&data)?;
        Ok(Self {
            manifest,
            data,
            fingerprint,
        })
    }
    pub fn manifest(&self) -> &Manifest {
        &self.manifest
    }
    pub fn fingerprint(&self) -> &str {
        &self.fingerprint
    }
    /// Exact verified surface, including its local indices. No adjacent surface or padding.
    pub fn surface_bytes(&self, id: usize) -> Option<&[u8]> {
        self.manifest.surfaces.get(id)?.bytes(&self.data)
    }
    pub fn planes(&self, id: usize) -> Option<Planes<'_>> {
        self.manifest.surfaces.get(id)?.planes(&self.data)
    }
}
fn valid_digest(s: &str) -> bool {
    s.len() == 64
        && s.bytes()
            .all(|b| b.is_ascii_digit() || (b'a'..=b'f').contains(&b))
}
fn read(path: &Path, max: usize) -> Result<Vec<u8>> {
    let mut bytes = Vec::new();
    let file = File::open(path)?;
    let meta = file.metadata()?;
    ensure!(
        meta.is_file() && meta.len() > 0 && meta.len() <= max as u64,
        "invalid file size"
    );
    bytes.reserve_exact(meta.len() as usize);
    file.take(max as u64 + 1).read_to_end(&mut bytes)?;
    ensure!(bytes.len() as u64 == meta.len(), "file length changed");
    Ok(bytes)
}
pub fn sha256(bytes: &[u8]) -> String {
    digest::digest(&digest::SHA256, bytes)
        .as_ref()
        .iter()
        .map(|b| format!("{b:02x}"))
        .collect()
}
