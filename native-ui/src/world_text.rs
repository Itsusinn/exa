//! Reuse one atlas and depth pass for instrument readings and public remains captions.
use egui::{Color32, Context, FontFamily, FontId, TextureId};

mod depth;
mod remains;
pub use depth::DepthSampling;
#[cfg(test)]
mod tests;

/// Scan at most five rows per device. Skip the tail beyond the pass limit.
pub const MAX_LABELS: usize = exa_protocol::MAX_EQUIPMENT * 5;
/// Limit each line to 128 Unicode scalars and each batch to 65536 glyph quads.
pub const MAX_CHARS: usize = 128;
pub const MAX_QUADS: usize = 65536;
const SIZE: f32 = 48.0;

/// Subtract eye position from device origin before adding local offsets. Order orthonormal axes right, up, outward.
#[derive(Clone, Copy)]
pub struct Label<'a> {
    pub center: [f32; 3],
    pub basis: [[f32; 3]; 3],
    pub color: [f32; 4],
    pub height: f32,
    pub max_width: f32,
    pub text: &'a str,
}

/// Upload ten f32 values in order: homogeneous clip.xyzw, atlas pixel uv and linear RGBA.
/// Normalize UVs in the shader using final dimensions so later HUD glyphs can expand the atlas.
pub type Vertex = [f32; 10];

#[derive(Default)]
pub struct Mesh {
    vertices: Vec<Vertex>,
    indices: Vec<u32>,
    labels: usize,
}

impl Mesh {
    pub fn vertices(&self) -> &[Vertex] {
        &self.vertices
    }

    pub fn indices(&self) -> &[u32] {
        &self.indices
    }

    pub fn texture_id(&self) -> TextureId {
        TextureId::default()
    }

    pub fn labels(&self) -> usize {
        self.labels
    }

    /// Clear before run_with because menus can skip the entire world callback.
    pub fn clear(&mut self) {
        self.vertices.clear();
        self.indices.clear();
        self.labels = 0;
    }

    /// Supply column-major clip_from_relative on every world pass and retain only the last pass.
    /// Leave empty without a body font. Report startup failures via theme::fonts.
    pub fn rebuild<'a>(
        &mut self,
        ctx: &Context,
        clip_from_relative: [[f32; 4]; 4],
        labels: impl IntoIterator<Item = Label<'a>>,
    ) {
        self.rebuild_with_remains(ctx, clip_from_relative, labels, []);
    }

    /// Supply world-space bag markers relative to the current eye, before adding the caption offset.
    pub fn rebuild_with_remains<'a>(
        &mut self,
        ctx: &Context,
        clip_from_relative: [[f32; 4]; 4],
        labels: impl IntoIterator<Item = Label<'a>>,
        bags: impl IntoIterator<Item = [f32; 3]>,
    ) {
        self.rebuild_sampled(ctx, clip_from_relative, labels, bags, DepthSampling::Center);
    }

    /// Match the resolved scene depth without moving glyphs or bag captions on screen.
    pub fn rebuild_sampled<'a>(
        &mut self,
        ctx: &Context,
        clip_from_relative: [[f32; 4]; 4],
        labels: impl IntoIterator<Item = Label<'a>>,
        bags: impl IntoIterator<Item = [f32; 3]>,
        sampling: DepthSampling,
    ) {
        self.rebuild_rows(ctx, clip_from_relative, labels, bags, sampling, 14.);
    }

    /// The host selects whole panels with distance hysteresis. Allow room for
    /// local label offsets around the furthest visible mount at 15 metres.
    pub fn rebuild_panels<'a>(
        &mut self,
        ctx: &Context,
        clip_from_relative: [[f32; 4]; 4],
        labels: impl IntoIterator<Item = Label<'a>>,
        bags: impl IntoIterator<Item = [f32; 3]>,
        sampling: DepthSampling,
    ) {
        self.rebuild_rows(ctx, clip_from_relative, labels, bags, sampling, 16.);
    }

    fn rebuild_rows<'a>(
        &mut self,
        ctx: &Context,
        clip_from_relative: [[f32; 4]; 4],
        labels: impl IntoIterator<Item = Label<'a>>,
        bags: impl IntoIterator<Item = [f32; 3]>,
        sampling: DepthSampling,
        range: f32,
    ) {
        self.clear();
        let instruments = labels.into_iter().take(MAX_LABELS).map(|row| (row, false));
        let captions = remains::captions(clip_from_relative, bags).map(|row| (row, true));
        ctx.fonts_mut(|fonts| {
            if fonts
                .definitions()
                .families
                .get(&FontFamily::Proportional)
                .is_none_or(Vec::is_empty)
            {
                return;
            }
            for (label, outlined) in instruments.chain(captions) {
                let Some(plane) = Plane::visible(&label, &clip_from_relative, range) else {
                    continue;
                };
                let bias = if outlined { 0. } else { sampling.bias(&plane) };
                let text = label.text;
                if text.is_empty()
                    || text.len() > 4 * MAX_CHARS
                    || text.chars().count() > MAX_CHARS
                    || text.chars().any(char::is_control)
                {
                    continue;
                }
                let galley = fonts.layout_no_wrap(
                    text.to_owned(),
                    FontId::proportional(SIZE),
                    Color32::WHITE,
                );
                let [row] = galley.rows.as_slice() else {
                    continue;
                };
                let mesh = &row.visuals.mesh;
                if mesh.indices.is_empty() || mesh.texture_id != self.texture_id() {
                    continue;
                }
                // Stop at a row boundary on capacity exhaustion to avoid displaying partial numbers.
                let layers = if outlined { remains::LAYERS.len() } else { 1 };
                if self.vertices.len() + layers * mesh.vertices.len() > MAX_QUADS * 4
                    || self.indices.len() + layers * mesh.indices.len() > MAX_QUADS * 6
                {
                    break;
                }
                let scale =
                    (label.height / SIZE).min(label.max_width / galley.rect.width().max(1.));
                let center = galley.rect.center() - row.pos;
                for &[dx, dy] in &remains::LAYERS[remains::LAYERS.len() - layers..] {
                    let base = self.vertices.len() as u32;
                    self.vertices.extend(mesh.vertices.iter().map(|v| {
                        let delta = (v.pos.to_vec2() - center) * scale;
                        let [x, y, z, w] = plane.at(delta.x + dx, -delta.y + dy);
                        let z = depth::adjust(z, w, bias);
                        let [r, g, b, a] = if dx == 0. && dy == 0. {
                            label.color
                        } else {
                            [0.009, 0.008, 0.006, 1.]
                        };
                        [x, y, z, w, v.uv.x, v.uv.y, r, g, b, a]
                    }));
                    self.indices.extend(mesh.indices.iter().map(|i| base + i));
                }
                self.labels += 1;
            }
        });
    }
}

struct Plane {
    origin: [f32; 4],
    right: [f32; 4],
    up: [f32; 4],
}

impl Plane {
    fn at(&self, x: f32, y: f32) -> [f32; 4] {
        std::array::from_fn(|i| self.origin[i] + x * self.right[i] + y * self.up[i])
    }

    fn visible(label: &Label<'_>, m: &[[f32; 4]; 4], range: f32) -> Option<Self> {
        let [right, up, normal] = label.basis;
        let dot = |[x, y, z]: [f32; 3]| {
            let [a, b, c] = label.center;
            a * x + b * y + c * z
        };
        if !(dot(label.center) <= range * range
            && dot(normal) < 0.
            && label.height > 0.
            && label.max_width > 0.
            && label.color.iter().all(|c| c.is_finite()))
        {
            return None;
        }
        let transform = |[x, y, z]: [f32; 3], w: f32| {
            std::array::from_fn(|i| x * m[0][i] + y * m[1][i] + z * m[2][i] + w * m[3][i])
        };
        let plane = Self {
            origin: transform(label.center, 1.),
            right: transform(right, 0.),
            up: transform(up, 0.),
        };
        // Allow for glyph overhang and line spacing. Cull only rows entirely outside one clip plane.
        // Keep original w across near and viewport edges for per-triangle hardware clipping.
        let x = label.max_width * 0.5 + label.height;
        let y = label.height;
        let mut outside = [true; 6];
        for (dx, dy) in [(-x, -y), (x, -y), (-x, y), (x, y)] {
            let [x, y, z, w] = plane.at(dx, dy);
            for (reject, distance) in outside
                .iter_mut()
                .zip([w + x, w - x, w + y, w - y, z, w - z])
            {
                if !distance.is_finite() {
                    return None;
                }
                *reject &= distance < 0.;
            }
        }
        (!outside.contains(&true)).then_some(plane)
    }
}
