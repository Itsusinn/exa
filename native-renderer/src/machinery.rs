//! R7 工业设备局部装配。右手系、Y 向上、单位米，原点为设备占地最小角。
//! 调用方按 (Shape, V5) 缓存 Model，按 (Mesh, Finish) 分批，再加设备世界平移。
//! Bounds 仅包围静态画面，不能用于碰撞或选取。
use crate::{
    components::{Library, Vertex},
    Bounds,
};
use anyhow::{ensure, Context, Result};
use exa_client::presentation::{equipment_ports, tank_nozzle_length_m};
use exa_protocol::{Equipment, EquipmentKind as K};
use glam::{vec3 as v, Mat3, Vec3};
use std::{
    f32::consts::{PI, TAU},
    hash::{Hash, Hasher},
};

mod assembly;
mod primitives;
#[cfg(test)]
mod tests;
mod utility;

const C: Vec3 = Vec3::splat(0.5);
const X: Vec3 = Vec3::X;
const Y: Vec3 = Vec3::Y;
const Z: Vec3 = Vec3::Z;
const I: Mat3 = Mat3::IDENTITY;

/// 只保留共享查询返回的局部半格端口。旧直管和等价显式接头共用一份装配。
#[derive(Clone, Debug, PartialEq, Eq, Hash)]
pub struct Port {
    pub id: u8,
    pub circuit: u8,
    pub normal: [i32; 3],
    half: [i32; 3],
}
impl Port {
    pub fn position(&self) -> Vec3 {
        Vec3::from_array(self.half.map(|n| n as f32)) * 0.5
    }
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Shape {
    kind: K,
    axis: u8,
    size: [i32; 3],
    ports: Vec<Port>,
    // 由离散直径唯一确定。保留共享查询的精度，不重新计算罐壁交点。
    neck_bits: u32,
}
impl Hash for Shape {
    fn hash<H: Hasher>(&self, state: &mut H) {
        std::mem::discriminant(&self.kind).hash(state);
        self.axis.hash(state);
        self.size.hash(state);
        self.ports.hash(state);
        self.neck_bits.hash(state);
    }
}
impl Shape {
    pub fn ports(&self) -> &[Port] {
        &self.ports
    }
    pub fn from_device(device: &Equipment) -> Result<Self> {
        let kind = device.kind;
        ensure!(
            device.axis < kind.axis_count() && !(kind == K::PipeRack && device.axis == 1),
            "无效设备姿态"
        );
        if let Some([a, b]) = device.pipe_ends {
            ensure!(kind == K::Pipe && a < b && b < 6, "管口无效");
        }
        if let Some(size) = device.tank_size {
            ensure!(
                matches!(kind, K::Tank | K::Vessel) && size.valid(),
                "罐体规格无效"
            );
        }
        match &device.column_design {
            Some(d) => ensure!(kind.is_column() && d.valid(), "塔体设计无效"),
            None => ensure!(!kind.is_column(), "缺少塔体设计"),
        }
        // 先平移再查询，远处坐标转 f32 时不会丢失半格。预览无需有效持久 ID。
        let mut local = device.clone();
        local.origin = [0; 3];
        let mut ports = Vec::new();
        for p in equipment_ports(&local) {
            let half = p.position.map(|x| (x * 2.0) as i32);
            ensure!(half.map(|x| x as f32 * 0.5) == p.position, "端口偏离半格");
            ports.push(Port {
                id: p.id,
                circuit: p.circuit,
                normal: p.normal,
                half,
            });
        }
        Ok(Self {
            kind,
            axis: if kind == K::Pipe { 0 } else { device.axis },
            size: device.size(),
            ports,
            neck_bits: tank_nozzle_length_m(&local).to_bits(),
        })
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub enum Mesh {
    Part(&'static str, usize),
    Block,
    Cylinder(u8),
}
impl Mesh {
    /// 原部件直接借用 GLB 解码结果。单位附件按边数共享，索引为逆时针三角形。
    pub fn data(self, library: &Library) -> Result<(&[Vertex], &[u32])> {
        match self {
            Self::Part(name, index) => {
                let p = library
                    .get(name)
                    .and_then(|c| c.parts.get(index))
                    .context("缺少工业模型表面")?;
                Ok((&p.vertices, &p.indices))
            }
            _ => primitives::data(self),
        }
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub enum Finish {
    Original(usize),
    Warm,
    Cool,
    Brass,
    Marine,
    Copper,
}
use Finish::*;
/// 线性 RGBA、金属度、粗糙度和清漆（强度、粗糙度）。纹理细节由图形层处理。
pub struct Surface<'a> {
    pub name: &'a str,
    pub color: [f32; 4],
    pub metallic: f32,
    pub roughness: f32,
    pub coat: [f32; 2],
}
impl Finish {
    pub fn surface(self, lib: &Library) -> Result<Surface<'_>> {
        let (name, color) = match self {
            Original(index) => {
                let m = lib.materials().get(index).context("工业材质索引无效")?;
                return Ok(Surface {
                    name: &m.name,
                    color: m.base_color,
                    metallic: m.metallic,
                    roughness: m.roughness,
                    coat: [0.0; 2],
                });
            }
            Warm => ("Warm_process", [0.68, 0.245, 0.055, 1.0]),
            Cool => ("Cool_process", [0.045, 0.29, 0.57, 1.0]),
            Brass => ("Safety_brass", [0.7, 0.49, 0.13, 1.0]),
            Marine => ("Marine_enamel", [0.055, 0.23, 0.24, 1.0]),
            Copper => ("Safety_brass", [0.7529422, 0.26225066, 0.08865559, 1.0]),
        };
        let metal = matches!(self, Brass | Copper);
        Ok(Surface {
            name,
            color,
            metallic: if metal { 1.0 } else { 0.0 },
            roughness: if metal { 0.30 } else { 0.38 },
            coat: if metal { [0.0; 2] } else { [0.28, 0.24] },
        })
    }
}

#[derive(Debug, PartialEq)]
pub struct Instance {
    pub mesh: Mesh,
    pub finish: Finish,
    pub offset: Vec3,
    pub basis: Mat3,
    pub normal_matrix: Mat3,
}
impl Instance {
    pub fn transform(&self, vertex: &Vertex) -> Vertex {
        Vertex {
            position: (self.offset + self.basis * Vec3::from_array(vertex.position)).to_array(),
            normal: (self.normal_matrix * Vec3::from_array(vertex.normal))
                .normalize()
                .to_array(),
            uv: vertex.uv,
        }
    }
}
#[derive(Debug, PartialEq)]
pub struct Mount {
    pub position: Vec3,
    /// 面板 +Z 朝外，+Y 朝上。
    pub basis: Mat3,
    pub shoe_depth: f32,
}
#[derive(Debug)]
pub struct Model {
    pub instances: Vec<Instance>,
    pub bounds: Bounds,
    pub instrument: Option<Mount>,
    /// 箭头原点为格心，+X 指向默认出口，反向时同时取反 X、Y 列。
    pub pump_basis: Option<Mat3>,
    /// 线缆接线盒中心。跨格方向取共享 wiring::faces 的六面掩码。
    pub junction: Option<Vec3>,
}
pub const WIRE_DIRECTIONS: [Vec3; 6] = [Vec3::NEG_X, X, Vec3::NEG_Y, Y, Vec3::NEG_Z, Z];

struct Builder<'a> {
    v5: bool,
    lib: &'a Library,
    items: Vec<Instance>,
    steel: Finish,
    graphite: Finish,
    porcelain: Finish,
}

pub fn build(library: &Library, shape: &Shape) -> Result<Model> {
    build_with_v5(library, shape, true)
}

/// V5 仅选择静态附件。缓存模型时应同时区分形状和 V5 设置。
pub fn build_with_v5(library: &Library, shape: &Shape, v5: bool) -> Result<Model> {
    let first = |name| -> Result<Finish> {
        Ok(Original(
            library
                .get(name)
                .and_then(|c| c.parts.first())
                .with_context(|| format!("缺少部件 {name}"))?
                .material,
        ))
    };
    let mut b = Builder {
        v5,
        lib: library,
        items: Vec::new(),
        steel: first("pipe_shaft")?,
        graphite: first("plinth")?,
        porcelain: Original(
            library
                .materials()
                .iter()
                .position(|m| m.name.replace(' ', "_") == "Gauge_porcelain")
                .context("缺少表盘瓷面")?,
        ),
    };
    b.assemble(shape)?;
    let mut bounds = Bounds {
        min: Vec3::splat(f32::INFINITY),
        max: Vec3::splat(f32::NEG_INFINITY),
    };
    for item in &b.items {
        ensure!(
            item.basis.determinant() > 0.0 && item.normal_matrix.is_finite(),
            "无效装配变换"
        );
        item.finish.surface(library)?;
        for vertex in item.mesh.data(library)?.0 {
            let p = item.offset + item.basis * Vec3::from_array(vertex.position);
            ensure!(p.is_finite(), "设备坐标溢出");
            bounds.min = bounds.min.min(p);
            bounds.max = bounds.max.max(p);
        }
    }
    ensure!(bounds.min.cmple(bounds.max).all(), "设备模型为空");
    Ok(Model {
        instances: b.items,
        bounds,
        instrument: shape.mount(),
        pump_basis: (shape.kind == K::Pump).then(|| shape.pump_frame()),
        junction: (shape.kind == K::Cable).then_some(C),
    })
}

fn along(axis: Vec3) -> Mat3 {
    let reference = if axis.y.abs() < 0.9 { Y } else { Z };
    let radial = (reference - axis * reference.dot(axis)).normalize();
    Mat3::from_cols(axis, radial, axis.cross(radial))
}

impl Builder<'_> {
    fn add(&mut self, mesh: Mesh, offset: Vec3, basis: Mat3, finish: Finish) {
        self.items.push(Instance {
            mesh,
            offset,
            basis,
            normal_matrix: basis.inverse().transpose(),
            finish,
        });
    }
    fn part(
        &mut self,
        name: &'static str,
        at: Vec3,
        size: Vec3,
        frame: Mat3,
        paint: Option<Finish>,
    ) -> Result<()> {
        let component = self
            .lib
            .get(name)
            .with_context(|| format!("缺少部件 {name}"))?;
        for (i, part) in component.parts.iter().enumerate() {
            self.add(
                Mesh::Part(name, i),
                at,
                frame * Mat3::from_diagonal(size),
                paint.unwrap_or(Original(part.material)),
            );
        }
        Ok(())
    }
    fn block(&mut self, at: Vec3, size: Vec3, paint: Finish, frame: Mat3) {
        self.add(Mesh::Block, at, frame * Mat3::from_diagonal(size), paint);
    }
    fn disc(&mut self, at: Vec3, axis: Vec3, r: f32, depth: f32, sides: u8, paint: Finish) {
        let f = along(axis);
        self.add(
            Mesh::Cylinder(sides),
            at,
            Mat3::from_cols(f.z_axis * r, axis * depth, f.y_axis * r),
            paint,
        );
    }
    fn bolts(&mut self, at: Vec3, axis: Vec3, pitch: f32, count: u8, r: f32) {
        let f = along(axis);
        for i in 0..count {
            let (s, c) = (TAU * f32::from(i) / f32::from(count)).sin_cos();
            self.disc(
                at + (f.y_axis * c + f.z_axis * s) * pitch,
                axis,
                r,
                0.01,
                6,
                Brass,
            );
        }
    }
}
