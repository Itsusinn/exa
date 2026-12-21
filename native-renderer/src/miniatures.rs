//! R7 手持和地面物品。几何只按外观惰性生成，实例只需位置与动画时间。
//! 右手系，Y 向上，正面逆时针。手中沿用腕部坐标，地面用米。
use crate::Bounds;
use glam::{vec3, EulerRot, Mat4, Quat, Vec3};
use std::sync::LazyLock;

mod catalog;
mod devices;
mod geometry;
mod goods;
mod scenery;
mod tools;
mod vehicle;

#[cfg(test)]
mod tests;

use geometry::Mesh;

/// 供设备端缓存使用。Item 只含本地目录的稳定 ID，不含存档里的未知字符串。
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub enum Key {
    Item(&'static str),
    Unknown,
    Legacy,
    Remains,
}

#[repr(C)]
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Vertex {
    pub position: [f32; 3],
    pub normal: [f32; 3],
    /// 不透明 sRGB。光照前解码一次。
    pub srgb: [f32; 3],
    /// 仅旧掉落箱使用体素材质的 UV 与图案号。
    pub uv: [f32; 2],
    pub pattern: u32,
}

impl Vertex {
    pub fn linear_rgb(&self) -> [f32; 3] {
        self.srgb.map(|c| {
            if c <= 0.04045 {
                c / 12.92
            } else {
                ((c + 0.055) / 1.055).powf(2.4)
            }
        })
    }
}

#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Material {
    pub metallic: f32,
    pub roughness: f32,
}

const MATTE: Material = Material {
    metallic: 0.,
    roughness: 0.84,
};
const METAL: Material = Material {
    metallic: 0.46,
    roughness: 0.36,
};

#[derive(Clone, Copy)]
enum Pose {
    Block,
    Supply,
    Support,
    Crowbar,
    Knife,
    Hammer,
    Static,
}

pub struct Model {
    pub key: Key,
    pub vertices: Box<[Vertex]>,
    pub indices: Box<[u16]>,
    pub material: Material,
    pub bounds: Bounds,
    pub center: Vec3,
    /// 工具握点在手柄内部。其余物品托在掌上。
    pub grip: Option<Vec3>,
    pose: Pose,
}

impl Model {
    fn build(key: Key, mut mesh: Mesh, material: Material, pose: Pose) -> Self {
        let grip = matches!(pose, Pose::Crowbar | Pose::Hammer | Pose::Knife).then_some(Vec3::ZERO);
        if !matches!(pose, Pose::Static) {
            let b = mesh.bounds();
            let origin = grip.unwrap_or((b.min + b.max) * 0.5);
            let length = (b.max - b.min).max_element();
            for v in &mut mesh.vertices {
                v.position = ((Vec3::from(v.position) - origin) / length).into();
            }
        }
        let bounds = mesh.bounds();
        Self {
            key,
            vertices: mesh.vertices.into_boxed_slice(),
            indices: mesh.indices.into_boxed_slice(),
            material,
            bounds,
            center: (bounds.min + bounds.max) * 0.5,
            grip,
            pose,
        }
    }

    /// 单件传出生后的秒数，批绘共用一份时钟。重复发布同一实例时保留原时钟。
    /// 每批只需计算一次。实例平移在此变换之后应用，法线只旋转并归一化。
    pub fn ground_local(&self, seconds: f64) -> Mat4 {
        if matches!(self.pose, Pose::Static) {
            return Mat4::IDENTITY;
        }
        let phase = if seconds.is_finite() {
            (seconds * 0.65 % std::f64::consts::TAU) as f32
        } else {
            0.
        };
        let height = 0.28 + 0.028 * (3. * phase).sin();
        Mat4::from_scale_rotation_translation(
            Vec3::splat(0.38),
            Quat::from_rotation_y(phase),
            Vec3::Y * height,
        ) * Mat4::from_translation(-self.center)
    }

    /// position 来自 Ground 的 Instance 或遗物的显示位置，保留权威坐标不变。
    pub fn world(&self, position: [f32; 3], seconds: f64) -> Mat4 {
        Mat4::from_translation(position.into()) * self.ground_local(seconds)
    }

    /// 相对手腕的静态装配。detailed 对应 V11。手持不浮动、不投影。
    pub fn wrist(&self, detailed: bool) -> Option<Mat4> {
        use Pose::*;
        let (size, angles, offset) = match self.pose {
            Static => return None,
            Crowbar | Knife | Hammer => {
                let at = if detailed {
                    vec3(-0.055, 0.03, 0.015)
                } else {
                    Vec3::ZERO
                };
                let roll = if detailed { 12. } else { 3. };
                match self.pose {
                    Crowbar if detailed => (3.65, vec3(-11., 42., 2.), at),
                    Crowbar => (3.65, vec3(-17., 34., 5.), at),
                    Hammer => (
                        if detailed { 2.65 } else { 2.35 },
                        vec3(-10., -36., roll),
                        at,
                    ),
                    _ => (2.24, vec3(-10., -12., roll), at),
                }
            }
            Block | Supply | Support => {
                let (size, yaw) = match self.pose {
                    Block => (1.12, -21.),
                    Supply => (1.32, -12.),
                    _ => (1.25, -21.),
                };
                let mut at = vec3(0.03, 0.02 - self.bounds.min.y * size, -0.12);
                if detailed {
                    at += vec3(0.035, 0.015, 0.09);
                }
                (size, Vec3::Y * yaw, at)
            }
        };
        let [x, y, z] = angles.to_array().map(f32::to_radians);
        Some(Mat4::from_scale_rotation_translation(
            Vec3::splat(size),
            Quat::from_euler(EulerRot::YXZ, y, x, z),
            offset,
        ))
    }
}

/// 空 ID 表示空手。旧存档键、未登记 ID 与 Ground 的 unknown 共用一份模型。
pub fn item(id: &str) -> Option<&'static Model> {
    static UNKNOWN: LazyLock<Model> = LazyLock::new(|| {
        let mut m = Mesh::default();
        m.cube(Vec3::ZERO, Vec3::ONE, geometry::DARK);
        m.cube(Vec3::ZERO, vec3(1.03, 0.2, 1.03), geometry::BRASS);
        m.cube(Vec3::ZERO, vec3(0.2, 1.03, 1.04), geometry::BRASS);
        Model::build(Key::Unknown, m, MATTE, Pose::Support)
    });
    if id.is_empty() {
        return None;
    }
    Some(catalog::find(id).unwrap_or_else(|| LazyLock::force(&UNKNOWN)))
}

/// V6 关闭时不绘手持，地面使用共享客户端的旧掉落箱。
pub fn ground(id: &str, v6: bool) -> Option<&'static Model> {
    static LEGACY: LazyLock<Model> = LazyLock::new(|| {
        use exa_client::{presentation, session};
        let mut source = session::Model::default();
        source.items.push(exa_protocol::GroundItem3d {
            id: 1,
            position: [0.; 3],
            item_id: String::new(),
            instance: None,
        });
        let mut m = Mesh::default();
        for v in presentation::actors(&source).vertices {
            m.indices.push(m.vertices.len() as u16);
            m.vertices.push(Vertex {
                position: v.position,
                normal: v.normal,
                srgb: v.color,
                uv: v.uv,
                pattern: v.pattern,
            });
        }
        // 旧体素着色器的基值。图案 1 在绘制时另采木材纹理。
        Model::build(
            Key::Legacy,
            m,
            Material {
                metallic: 0.,
                roughness: 0.86,
            },
            Pose::Static,
        )
    });
    if v6 {
        item(id)
    } else {
        Some(&LEGACY)
    }
}

pub fn held(id: &str, v6: bool) -> Option<&'static Model> {
    if v6 {
        item(id)
    } else {
        None
    }
}

pub struct Label {
    pub text: &'static str,
    pub anchor: Vec3,
    pub visibility_end: f32,
    pub font_size: u32,
    pub outline: u32,
    pub pixel_size: f32,
    pub srgb: [u8; 3],
}

/// 始终面向相机。可见距离只限制文字，不影响包体和拾取。
pub const REMAINS_LABEL: Label = Label {
    text: "公共遗物包",
    anchor: vec3(0., 0.62, 0.),
    visibility_end: 7.,
    font_size: 28,
    outline: 5,
    pixel_size: 0.003,
    srgb: [0xe6, 0xe4, 0xdb],
};

pub fn remains() -> &'static Model {
    static BAG: LazyLock<Model> = LazyLock::new(|| {
        let mut mesh = Mesh::default();
        goods::remains(&mut mesh);
        Model::build(
            Key::Remains,
            mesh,
            Material {
                metallic: 0.,
                roughness: 1.,
            },
            Pose::Static,
        )
    });
    &BAG
}
