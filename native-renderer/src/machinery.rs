//! R7 industrial assemblies use right-handed Y-up metres from the minimum footprint corner.
//! Cache Model by (Shape, V5), batch by (Mesh, Finish), then add world translation.
//! Bounds cover only static visuals and are unsuitable for collision or picking.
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

/// Keep only local half-cell ports from shared queries. Legacy straight pipes share equivalent joint assemblies.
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
    // Discrete diameter fixes wall intersections. Preserve shared query precision.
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
            "invalid device pose"
        );
        if let Some([a, b]) = device.pipe_ends {
            ensure!(kind == K::Pipe && a < b && b < 6, "invalid pipe port");
        }
        if let Some(size) = device.tank_size {
            ensure!(
                matches!(kind, K::Tank | K::Vessel) && size.valid(),
                "invalid tank dimensions"
            );
        }
        match &device.column_design {
            Some(d) => ensure!(kind.is_column() && d.valid(), "invalid column design"),
            None => ensure!(!kind.is_column(), "missing column design"),
        }
        // Translate before querying to keep half cells at large f32 coordinates. Preview IDs need not persist.
        let mut local = device.clone();
        local.origin = [0; 3];
        let mut ports = Vec::new();
        for p in equipment_ports(&local) {
            let half = p.position.map(|x| (x * 2.0) as i32);
            ensure!(
                half.map(|x| x as f32 * 0.5) == p.position,
                "port off half-cell grid"
            );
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
    /// Borrow decoded GLB parts. Share unit fittings by side count and use counterclockwise triangles.
    pub fn data(self, library: &Library) -> Result<(&[Vertex], &[u32])> {
        match self {
            Self::Part(name, index) => {
                let p = library
                    .get(name)
                    .and_then(|c| c.parts.get(index))
                    .context("missing industrial model surface")?;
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
/// Linear RGBA, metalness, roughness and clearcoat strength and roughness. Graphics adds texture detail.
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
                let m = lib
                    .materials()
                    .get(index)
                    .context("invalid industrial material index")?;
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
    /// Panel +Z faces out and +Y points up.
    pub basis: Mat3,
    pub shoe_depth: f32,
}
#[derive(Debug)]
pub struct Model {
    pub instances: Vec<Instance>,
    pub bounds: Bounds,
    pub instrument: Option<Mount>,
    /// Centre the arrow in the cell with +X toward the default outlet. Negate both X and Y columns for reverse.
    pub pump_basis: Option<Mat3>,
    /// Cable junction centre. Use the six-bit wiring::faces mask for intercell directions.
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

/// V5 selects static fittings only. Include both shape and V5 in the model cache key.
pub fn build_with_v5(library: &Library, shape: &Shape, v5: bool) -> Result<Model> {
    let first = |name| -> Result<Finish> {
        Ok(Original(
            library
                .get(name)
                .and_then(|c| c.parts.first())
                .with_context(|| format!("missing part {name}"))?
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
                .context("missing porcelain gauge face")?,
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
            "invalid assembly transform"
        );
        item.finish.surface(library)?;
        for vertex in item.mesh.data(library)?.0 {
            let p = item.offset + item.basis * Vec3::from_array(vertex.position);
            ensure!(p.is_finite(), "device coordinate overflow");
            bounds.min = bounds.min.min(p);
            bounds.max = bounds.max.max(p);
        }
    }
    ensure!(bounds.min.cmple(bounds.max).all(), "empty device model");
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
            .with_context(|| format!("missing part {name}"))?;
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
