use std::ops::Range;

use anyhow::{bail, ensure, Result};
use egui::epaint::{Primitive, Vertex};
use egui::{ClippedPrimitive, Rect, TextureId};

pub(super) struct Draw {
    pub texture: TextureId,
    pub clip: [u32; 4],
    pub indices: Range<u32>,
    pub base: i32,
}

#[derive(Default)]
pub(super) struct Geometry {
    pub vertices: Vec<Vertex>,
    pub indices: Vec<u32>,
    pub draws: Vec<Draw>,
}

impl Geometry {
    pub fn prepare(
        &mut self,
        primitives: Vec<ClippedPrimitive>,
        [width, height]: [u32; 2],
        scale: f32,
        max_bytes: u64,
        available: impl Fn(TextureId) -> bool,
    ) -> Result<()> {
        self.vertices.clear();
        self.indices.clear();
        self.draws.clear();
        ensure!(width > 0 && height > 0, "zero UI target dimension");
        ensure!(scale.is_finite() && scale > 0.0, "invalid UI scale");
        let sx = 2.0 * scale / width as f32;
        let sy = 2.0 * scale / height as f32;
        for primitive in primitives {
            let Primitive::Mesh(mesh) = primitive.primitive else {
                bail!("egui PaintCallback unsupported by UI painter");
            };
            ensure!(
                mesh.indices.len().is_multiple_of(3) && mesh.is_valid(),
                "invalid UI triangle index"
            );
            let Some(clip) = scissor(primitive.clip_rect, scale, [width, height])? else {
                continue;
            };
            if mesh.indices.is_empty() {
                continue;
            }
            let texture = mesh.texture_id;
            ensure!(available(texture), "missing UI texture {texture:?}");
            let base = i32::try_from(self.vertices.len())?;
            let start = u32::try_from(self.indices.len())?;
            let end = u32::try_from(self.indices.len() + mesh.indices.len())?;
            let count = self.vertices.len() + mesh.vertices.len();
            ensure!(
                count <= i32::MAX as usize
                    && count as u64 * size_of::<Vertex>() as u64 <= max_bytes
                    && u64::from(end) * 4 <= max_bytes,
                "UI mesh exceeds buffer limit"
            );
            for mut vertex in mesh.vertices {
                vertex.pos.x = vertex.pos.x * sx - 1.0;
                vertex.pos.y = 1.0 - vertex.pos.y * sy;
                ensure!(
                    vertex.pos.is_finite() && vertex.uv.is_finite(),
                    "invalid UI vertex"
                );
                self.vertices.push(vertex);
            }
            self.indices.extend(mesh.indices);
            self.draws.push(Draw {
                texture,
                clip,
                indices: start..end,
                base,
            });
        }
        Ok(())
    }
}

// Round adjacent rectangles consistently to avoid overlaps and gaps at fractional DPI.
fn scissor(rect: Rect, scale: f32, [w, h]: [u32; 2]) -> Result<Option<[u32; 4]>> {
    let edge = |point: f32, limit: u32| -> Result<u32> {
        ensure!(!point.is_nan(), "invalid scissor coordinates");
        Ok(((point * scale).round() as u32).min(limit))
    };
    let x = edge(rect.min.x, w)?;
    let y = edge(rect.min.y, h)?;
    let right = edge(rect.max.x, w)?;
    let bottom = edge(rect.max.y, h)?;
    Ok((right > x && bottom > y).then(|| [x, y, right - x, bottom - y]))
}
