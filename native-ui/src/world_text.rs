//! 三维仪表文字。只借用当前遍的字体，绝不向 HUD 提交形状或交互区域。
use egui::{Color32, Context, FontFamily, FontId, TextureId};

#[cfg(test)]
mod tests;

/// 每台设备最多五行。超出扫描上限的尾部不参与本遍。
pub const MAX_LABELS: usize = exa_protocol::MAX_EQUIPMENT * 5;
/// 每行最多 128 个 Unicode 标量，整批最多 65536 个字形四边形。
pub const MAX_CHARS: usize = 128;
pub const MAX_QUADS: usize = 65536;
const SIZE: f32 = 48.0;

/// 由宿主先将设备原点减去眼位，再加局部偏移。正交单位基按右、上、外排列。
#[derive(Clone, Copy)]
pub struct Label<'a> {
    pub center: [f32; 3],
    pub basis: [[f32; 3]; 3],
    pub color: [f32; 4],
    pub height: f32,
    pub max_width: f32,
    pub text: &'a str,
}

/// 可直接上传的十个 f32，依次为齐次 clip.xyzw、图集像素 uv、线性 RGBA。
/// 在着色器按最终纹理尺寸归一化 UV，允许本遍后续 HUD 字形扩充图集。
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

    /// 宿主在 run_with 前也要清空，菜单可能跳过整个世界回调。
    pub fn clear(&mut self) {
        self.vertices.clear();
        self.indices.clear();
        self.labels = 0;
    }

    /// 在世界回调每一遍调用，传入列主序 clip_from_relative。只保留最后一遍。
    /// 缺少正文字体时留空，启动诊断由 theme::fonts 负责。
    pub fn rebuild<'a>(
        &mut self,
        ctx: &Context,
        clip_from_relative: [[f32; 4]; 4],
        labels: impl IntoIterator<Item = Label<'a>>,
    ) {
        self.clear();
        ctx.fonts_mut(|fonts| {
            if fonts
                .definitions()
                .families
                .get(&FontFamily::Proportional)
                .is_none_or(Vec::is_empty)
            {
                return;
            }
            for label in labels.into_iter().take(MAX_LABELS) {
                let Some(plane) = Plane::visible(&label, &clip_from_relative) else {
                    continue;
                };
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
                // 容量不足时整行停止，不能把半个数值显示给玩家。
                if self.vertices.len() + mesh.vertices.len() > MAX_QUADS * 4
                    || self.indices.len() + mesh.indices.len() > MAX_QUADS * 6
                {
                    break;
                }
                let scale =
                    (label.height / SIZE).min(label.max_width / galley.rect.width().max(1.));
                let center = galley.rect.center() - row.pos;
                let base = self.vertices.len() as u32;
                self.vertices.extend(mesh.vertices.iter().map(|v| {
                    let delta = (v.pos.to_vec2() - center) * scale;
                    let [x, y, z, w] = plane.at(delta.x, -delta.y);
                    let [r, g, b, a] = label.color;
                    [x, y, z, w, v.uv.x, v.uv.y, r, g, b, a]
                }));
                self.indices.extend(mesh.indices.iter().map(|i| base + i));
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

    fn visible(label: &Label<'_>, m: &[[f32; 4]; 4]) -> Option<Self> {
        let [right, up, normal] = label.basis;
        let dot = |[x, y, z]: [f32; 3]| {
            let [a, b, c] = label.center;
            a * x + b * y + c * z
        };
        if !(dot(label.center) <= 14. * 14.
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
        // 给字形外伸和行距留余量。只剔除完全在同一裁剪面外的行，
        // 跨过近面或屏幕边缘时保留原始 w，交由 GPU 逐三角形裁剪。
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
