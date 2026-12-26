//! Shared physical dimensions and process ports, independent of collision and network code.
use crate::{Equipment, EquipmentKind, TankSize};

#[derive(Clone, Copy, Debug, PartialEq)]
pub struct EquipmentPort {
    /// Stable within a device. A circuit groups material ports; different circuits
    /// never mix. Planning devices may have more than two ports in a circuit.
    pub id: u8,
    pub circuit: u8,
    pub position: [f32; 3],
    pub normal: [i32; 3],
}

fn fill_height_m(size: TankSize) -> f64 {
    f64::from(size.height) - 0.2
}

fn area_m2(size: TankSize) -> f64 {
    let radius = f64::from(size.diameter) / 2.0 - 0.1;
    std::f64::consts::PI * radius * radius
}

/// Construction and process calculations share the same cylindrical volume.
/// Callers validate construction dimensions before accepting a design.
pub fn tank_capacity_for_size(size: TankSize) -> f64 {
    area_m2(size) * fill_height_m(size)
}

/// The retained cylindrical model excludes the top 0.2 m from fluid capacity.
pub fn tank_fill_height_m(device: &Equipment) -> f64 {
    fill_height_m(device.tank_size_or_default())
}

pub fn tank_area_m2(device: &Equipment) -> f64 {
    area_m2(device.tank_size_or_default())
}

pub fn tank_capacity_m3(device: &Equipment) -> f64 {
    tank_capacity_for_size(device.tank_size_or_default())
}

/// Fixed lumped mass centre used by the existing sealed-vessel energy model.
pub fn tank_centroid_height_m(device: &Equipment) -> f64 {
    tank_fill_height_m(device) / 2.0
}

/// Fixed process model for the 3 x 2 x 3 reboiler. Changing this requires migration.
pub const REBOILER_VOLUME_M3: f64 = 2.0;

pub fn process_capacity_m3(device: &Equipment) -> f64 {
    if device.kind.is_utility() {
        0.0
    } else if device.kind == EquipmentKind::Reboiler {
        REBOILER_VOLUME_M3
    } else {
        tank_capacity_m3(device)
    }
}

pub fn process_centroid_height_m(device: &Equipment) -> f64 {
    if device.kind == EquipmentKind::Reboiler {
        1.0
    } else {
        tank_centroid_height_m(device)
    }
}

/// The nearest cell-centred row to the axis, retaining local z=0.5 for old tanks.
pub fn tank_nozzle_z_m(device: &Equipment) -> f32 {
    ((device.size()[0] - 1).max(0) / 2) as f32 + 0.5
}

/// Neck length reaches inside the cylindrical wall; the original neck is 0.4 m.
pub fn tank_nozzle_length_m(device: &Equipment) -> f32 {
    let centre = device.size()[0] as f32 / 2.0;
    let radius = centre - 0.1;
    let offset = tank_nozzle_z_m(device) - centre;
    (centre - (radius * radius - offset * offset).max(0.0).sqrt() + 0.1).max(0.4)
}

/// Face order is part of the protocol: -X, +X, -Y, +Y, -Z, +Z.
pub fn face_normal(face: u8) -> Option<[i32; 3]> {
    if face >= 6 {
        return None;
    }
    let mut normal = [0; 3];
    normal[usize::from(face / 2)] = if face.is_multiple_of(2) { -1 } else { 1 };
    Some(normal)
}

/// A pipe's positive reading is from its first face to its second face.
/// Old pipes retain their axis-aligned pair when no explicit faces were saved.
pub fn pipe_faces(device: &Equipment) -> [u8; 2] {
    device
        .pipe_ends
        .filter(|ends| ends[0] < ends[1] && ends[1] < 6)
        .unwrap_or([device.axis.min(2) * 2, device.axis.min(2) * 2 + 1])
}

/// Twelve T fittings: one opposing main pair and one of four perpendicular faces.
/// Port order is the main negative end, main positive end, then the branch.
pub fn tee_faces(axis: u8) -> [u8; 3] {
    let main = (axis / 4).min(2);
    let branch = (0..6)
        .filter(|face| face / 2 != main)
        .nth(usize::from(axis % 4))
        .expect("four perpendicular faces");
    [main * 2, main * 2 + 1, branch]
}

/// World-space ports for connectivity and interaction queries.
pub fn ports(device: &Equipment) -> Vec<EquipmentPort> {
    ports_at(device, device.origin.map(|v| v as f32))
}

/// Ports relative to the footprint corner, preserving half-cell precision
/// even when a preview's world origin cannot be represented exactly.
pub fn local_ports(device: &Equipment) -> Vec<EquipmentPort> {
    ports_at(device, [0.0; 3])
}

fn ports_at(device: &Equipment, origin: [f32; 3]) -> Vec<EquipmentPort> {
    use EquipmentKind::*;
    match device.kind {
        Column | RefluxColumn => column_ports(device, origin),
        Condenser | Reboiler => unit_ports(device.kind, origin),
        Pipe => fitting_ports(origin, &pipe_faces(device)),
        Tee => fitting_ports(origin, &tee_faces(device.axis)),
        Tank | Vessel | HeatExchanger | Pump | Valve => axial_ports(device, origin),
        PipeRack | Generator | Cable | WaterIntake | WaterPurifier => Vec::new(),
    }
}

fn column_ports(device: &Equipment, origin: [f32; 3]) -> Vec<EquipmentPort> {
    let Some(design) = device.column_design.as_ref().filter(|d| d.valid()) else {
        return vec![];
    };
    let n = f32::from(design.spec.trays);
    let mut result: Vec<_> = [n + 1.5 - f32::from(design.spec.feed_tray), n + 1.5, 0.5]
        .into_iter()
        .enumerate()
        .map(|(id, y)| EquipmentPort {
            id: id as u8,
            circuit: id as u8,
            position: [
                origin[0]
                    + if id == 0 {
                        0.0
                    } else {
                        f32::from(design.diameter)
                    },
                origin[1] + y,
                origin[2] + tank_nozzle_z_m(device),
            ],
            normal: [if id == 0 { -1 } else { 1 }, 0, 0],
        })
        .collect();
    if device.kind == EquipmentKind::RefluxColumn {
        for (id, y, sign) in [(3, n + 0.5, 1), (4, 1.5, -1)] {
            result.push(EquipmentPort {
                id,
                circuit: id,
                position: [
                    origin[0] + tank_nozzle_z_m(device),
                    origin[1] + y,
                    origin[2]
                        + if sign > 0 {
                            f32::from(design.diameter)
                        } else {
                            0.0
                        },
                ],
                normal: [0, 0, sign],
            });
        }
    }
    result
}

fn unit_ports(kind: EquipmentKind, origin: [f32; 3]) -> Vec<EquipmentPort> {
    let condenser = kind == EquipmentKind::Condenser;
    let mut ports = Vec::with_capacity(if condenser { 4 } else { 5 });
    let mut add = |circuit, offset: [f32; 3], normal| {
        ports.push(EquipmentPort {
            id: ports.len() as u8,
            circuit,
            position: std::array::from_fn(|i| origin[i] + offset[i]),
            normal,
        });
    };
    // Process nozzles precede both utility ports in the stable port order.
    let y = if condenser { 1.5 } else { 0.5 };
    add(0, [0.0, y, 0.5], [-1, 0, 0]);
    add(0, [3.0, y, 0.5], [1, 0, 0]);
    if !condenser {
        add(0, [2.5, 2.0, 0.5], [0, 1, 0]);
    }
    add(1, [0.0, 0.5, 2.5], [-1, 0, 0]);
    add(1, [3.0, 0.5, 2.5], [1, 0, 0]);
    ports
}

fn axial_ports(device: &Equipment, origin: [f32; 3]) -> Vec<EquipmentPort> {
    let axis = if matches!(
        device.kind,
        EquipmentKind::Tank | EquipmentKind::Vessel | EquipmentKind::HeatExchanger
    ) {
        0
    } else {
        device.axis.min(2) as usize
    };
    let length = device.size()[axis] as f32;
    let circuits = if device.kind == EquipmentKind::HeatExchanger {
        2
    } else {
        1
    };
    (0..circuits)
        .flat_map(|circuit| {
            [-1, 1].into_iter().map(move |sign| {
                let mut position = origin.map(|v| v + 0.5);
                if circuits == 2 {
                    position[2] += f32::from(circuit) * 2.0;
                } else if matches!(device.kind, EquipmentKind::Tank | EquipmentKind::Vessel) {
                    position[2] = origin[2] + tank_nozzle_z_m(device);
                }
                position[axis] = origin[axis] + if sign < 0 { 0.0 } else { length };
                let mut normal = [0; 3];
                normal[axis] = sign;
                EquipmentPort {
                    id: circuit * 2 + u8::from(sign > 0),
                    circuit,
                    position,
                    normal,
                }
            })
        })
        .collect()
}

fn fitting_ports(origin: [f32; 3], faces: &[u8]) -> Vec<EquipmentPort> {
    faces
        .iter()
        .enumerate()
        .map(|(id, &face)| {
            let normal = face_normal(face).expect("pipe faces are bounded");
            EquipmentPort {
                id: id as u8,
                circuit: 0,
                position: std::array::from_fn(|i| origin[i] + 0.5 + normal[i] as f32 * 0.5),
                normal,
            }
        })
        .collect()
}

/// Geometric port connection, shared with the authoritative process graph.
pub fn connected(a: EquipmentPort, b: EquipmentPort) -> bool {
    a.position == b.position && (0..3).all(|i| a.normal[i] == -b.normal[i])
}
