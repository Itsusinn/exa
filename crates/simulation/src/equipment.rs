//! Shared device geometry, occupancy and ray selection for authority and prediction.
use crate::{grid::Grid, targeting::frontier::Obstacles, EYE_HEIGHT};
use exa_model::{
    block::{AIR, WATER},
    player::PlayerInput,
    ColumnDesign, Equipment, EquipmentKind, TankSize, BLOCK_REACH,
};

pub use exa_model::geometry::*;
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct CollisionBox {
    pub min: [f32; 3],
    pub max: [f32; 3],
}
impl CollisionBox {
    pub fn overlaps(&self, other: &Self) -> bool {
        (0..3).all(|i| self.min[i] < other.max[i] && self.max[i] > other.min[i])
    }
    pub fn contains(&self, point: [f32; 3]) -> bool {
        (0..3).all(|i| point[i] >= self.min[i] && point[i] < self.max[i])
    }
}

#[derive(Clone, Copy, Debug, PartialEq)]
pub struct WorldHit {
    pub position: [i32; 3],
    pub normal: [i32; 3],
    pub equipment: Option<u64>,
    pub distance: f32,
}

/// Anchor the entire footprint outside the selected voxel face, including on negative axes.
/// The authority still validates bounds, inventory and occupancy before committing placement.
pub fn placement_origin(hit: WorldHit, kind: EquipmentKind) -> [i32; 3] {
    placement_origin_sized(hit, kind, None)
}

pub fn placement_origin_sized(
    hit: WorldHit,
    kind: EquipmentKind,
    tank_size: Option<TankSize>,
) -> [i32; 3] {
    placement_origin_configured(hit, kind, tank_size, None)
}

pub fn placement_origin_configured(
    hit: WorldHit,
    kind: EquipmentKind,
    tank_size: Option<TankSize>,
    column_design: Option<&ColumnDesign>,
) -> [i32; 3] {
    let size = kind.configured_size(tank_size, column_design);
    std::array::from_fn(|i| match hit.normal[i] {
        -1 => hit.position[i].saturating_sub(size[i]),
        1 => hit.position[i].saturating_add(1),
        _ => hit.position[i],
    })
}

pub fn bounds(device: &Equipment) -> CollisionBox {
    let min = device.origin.map(|v| v as f32);
    let size = device.size();
    CollisionBox {
        min,
        max: std::array::from_fn(|i| min[i] + size[i] as f32),
    }
}

pub fn occupied_cells(device: &Equipment) -> Vec<[i32; 3]> {
    let size = device.size();
    (0..size[1])
        .flat_map(|y| (0..size[2]).flat_map(move |z| (0..size[0]).map(move |x| [x, y, z])))
        .filter_map(|offset| {
            Some([
                device.origin[0].checked_add(offset[0])?,
                device.origin[1].checked_add(offset[1])?,
                device.origin[2].checked_add(offset[2])?,
            ])
        })
        .collect()
}

/// One independent rack frame may share its cell with one horizontal pipe.
/// The frame ends at the lower tangent of the pipe (local y = 0.375).
pub fn rack_compatible(a: &Equipment, b: &Equipment) -> bool {
    let pipe = match (a.kind, b.kind) {
        (EquipmentKind::PipeRack, EquipmentKind::Pipe) => b,
        (EquipmentKind::Pipe, EquipmentKind::PipeRack) => a,
        _ => return false,
    };
    a.origin == b.origin && pipe_faces(pipe).iter().all(|face| *face != 2 && *face != 3)
}

/// Conservative circular tank envelope made of 32 narrow strips, plus its nozzles.
/// The same geometry is used for picking, server movement and client replay.
pub fn collision_boxes(device: &Equipment) -> Vec<CollisionBox> {
    let origin = device.origin.map(|v| v as f32);
    let translated = |min: [f32; 3], max: [f32; 3]| CollisionBox {
        min: std::array::from_fn(|i| origin[i] + min[i]),
        max: std::array::from_fn(|i| origin[i] + max[i]),
    };
    match device.kind {
        EquipmentKind::Generator => vec![
            translated([0.06, 0.0, 0.1], [0.94, 0.72, 0.9]),
            translated([0.66, 0.72, 0.18], [0.86, 0.98, 0.38]),
        ],
        EquipmentKind::Cable => vec![translated([0.26; 3], [0.74; 3])],
        EquipmentKind::WaterIntake => vec![
            translated([0.1, 0.0, 0.1], [0.9, 0.2, 0.9]),
            translated([0.15, 0.2, 0.16], [0.85, 0.86, 0.82]),
        ],
        EquipmentKind::WaterPurifier => vec![
            translated([0.08, 0.0, 0.12], [0.92, 0.92, 0.5]),
            translated([0.1, 0.12, 0.5], [0.9, 0.86, 0.88]),
        ],
        EquipmentKind::Pipe | EquipmentKind::Tee => (if device.kind == EquipmentKind::Tee {
            tee_faces(device.axis).to_vec()
        } else {
            pipe_faces(device).to_vec()
        })
        .into_iter()
        .map(|face| {
            let mut min = [0.375; 3];
            let mut max = [0.625; 3];
            let axis = usize::from(face / 2);
            if face % 2 == 0 {
                min[axis] = 0.0;
            } else {
                max[axis] = 1.0;
            }
            translated(min, max)
        })
        .collect(),
        EquipmentKind::Pump | EquipmentKind::Valve => {
            let mut min = [0.375; 3];
            let mut max = [0.625; 3];
            let axis = usize::from(device.axis.min(2));
            min[axis] = 0.0;
            max[axis] = 1.0;
            let mut shapes = vec![translated(min, max)];
            if device.kind != EquipmentKind::Pipe {
                shapes.push(translated([0.2; 3], [0.8; 3]));
            }
            shapes
        }
        EquipmentKind::PipeRack => {
            let shapes = [
                ([0.05, 0.0, 0.4], [0.15, 0.25, 0.6]),
                ([0.85, 0.0, 0.4], [0.95, 0.25, 0.6]),
                ([0.05, 0.25, 0.375], [0.95, 0.375, 0.625]),
            ];
            shapes
                .into_iter()
                .map(|(mut min, mut max)| {
                    if device.axis == 2 {
                        min.swap(0, 2);
                        max.swap(0, 2);
                    }
                    translated(min, max)
                })
                .collect()
        }
        EquipmentKind::Tank
        | EquipmentKind::Vessel
        | EquipmentKind::Column
        | EquipmentKind::RefluxColumn => {
            let mut boxes = Vec::with_capacity(34);
            let diameter = device.size()[0] as f32;
            let height = device.size()[1] as f32;
            let centre = diameter / 2.0;
            let shell_radius = if device.kind == EquipmentKind::Vessel || device.kind.is_column() {
                centre - 0.075
            } else {
                centre - 0.1
            };
            for band in 0..32 {
                let z0 = centre - shell_radius + band as f32 * (2.0 * shell_radius / 32.0);
                let z1 = z0 + 2.0 * shell_radius / 32.0;
                let nearest = if z0 <= centre && z1 >= centre {
                    0.0
                } else {
                    (z0 - centre).abs().min((z1 - centre).abs())
                };
                let radius = (shell_radius * shell_radius - nearest * nearest)
                    .max(0.0)
                    .sqrt();
                boxes.push(translated(
                    [centre - radius, 0.0, z0],
                    [centre + radius, height - 0.15, z1],
                ));
            }
            let nozzle_z = tank_nozzle_z_m(device);
            let neck = tank_nozzle_length_m(device);
            if device.kind.is_column() {
                for port in ports(device) {
                    boxes.push(port_neck_box(port, neck));
                }
                return boxes;
            }
            boxes.push(translated(
                [0.0, 0.375, nozzle_z - 0.125],
                [neck, 0.625, nozzle_z + 0.125],
            ));
            boxes.push(translated(
                [diameter - neck, 0.375, nozzle_z - 0.125],
                [diameter, 0.625, nozzle_z + 0.125],
            ));
            if device.kind == EquipmentKind::Vessel {
                boxes.push(translated(
                    [centre - 0.22, height - 0.15, centre - 0.22],
                    [centre + 0.22, height, centre + 0.22],
                ));
            }
            boxes
        }
        EquipmentKind::HeatExchanger => {
            let mut shapes = vec![translated([0.2, 0.15, 0.2], [1.8, 0.85, 2.8])];
            for z in [0.5, 2.5] {
                shapes.push(translated([0.0, 0.375, z - 0.125], [2.0, 0.625, z + 0.125]));
            }
            shapes
        }
        EquipmentKind::Condenser | EquipmentKind::Reboiler => {
            let mut shapes = vec![translated([0.2, 0.15, 0.2], [2.8, 1.85, 2.8])];
            shapes.extend(ports(device).into_iter().map(|p| port_neck_box(p, 0.3)));
            shapes
        }
    }
}

fn port_neck_box(port: EquipmentPort, length: f32) -> CollisionBox {
    let mut min = port.position.map(|p| p - 0.125);
    let mut max = port.position.map(|p| p + 0.125);
    let axis = port.normal.iter().position(|n| *n != 0).unwrap();
    if port.normal[axis] < 0 {
        min[axis] = port.position[axis];
        max[axis] = min[axis] + length;
    } else {
        max[axis] = port.position[axis];
        min[axis] = max[axis] - length;
    }
    CollisionBox { min, max }
}

pub fn ray_box(
    eye: [f32; 3],
    direction: [f32; 3],
    bounds: CollisionBox,
) -> Option<(f32, [i32; 3])> {
    let mut near = 0.0f32;
    let mut far = f32::INFINITY;
    let mut normal = [0; 3];
    for axis in 0..3 {
        if direction[axis].abs() < 1e-7 {
            if eye[axis] < bounds.min[axis] || eye[axis] > bounds.max[axis] {
                return None;
            }
        } else {
            let a = (bounds.min[axis] - eye[axis]) / direction[axis];
            let b = (bounds.max[axis] - eye[axis]) / direction[axis];
            let enter = a.min(b);
            if enter > near {
                near = enter;
                normal = [0; 3];
                normal[axis] = if direction[axis] > 0.0 { -1 } else { 1 };
            }
            far = far.min(a.max(b));
            if near > far {
                return None;
            }
        }
    }
    (far >= 0.0).then_some((near, normal))
}

pub fn target(map: &Grid, feet: [f32; 3], yaw: f32, pitch: f32) -> Option<WorldHit> {
    Obstacles::default().target(map, feet, yaw, pitch)
}

/// Interaction stops at the first surface, including water, unlike building.
pub fn gather_target(map: &Grid, feet: [f32; 3], yaw: f32, pitch: f32) -> Option<([i32; 3], u8)> {
    Obstacles::default().gather_target(map, feet, yaw, pitch)
}

pub(super) fn gather_hit(map: &Grid, hit: WorldHit) -> Option<([i32; 3], u8)> {
    use exa_model::block::{BIRCH_LEAVES, GRASS, LEAVES, PINE_LEAVES};
    let block = map.get(hit.position);
    (hit.equipment.is_none()
        && hit.distance <= 3.0
        && matches!(block, WATER | GRASS | LEAVES | BIRCH_LEAVES | PINE_LEAVES))
    .then_some((hit.position, block))
}

pub(super) fn ray_target(
    map: &Grid,
    feet: [f32; 3],
    yaw: f32,
    pitch: f32,
    water: bool,
    obstacles: Obstacles<'_>,
) -> Option<WorldHit> {
    let ray = trace(map, feet, yaw, pitch, |_| water)?;
    let hit = ray.surface?;
    (hit.known(map) && !obstacles.blocks_target(map, ray.eye, ray.direction, &hit)).then_some(hit)
}

impl WorldHit {
    pub(super) fn known(&self, map: &Grid) -> bool {
        self.equipment.is_some() || map.get(self.position) != 255
    }
}

/// Keep unknown cells in the trace so a miss can be distinguished from an occlusion.
pub(super) struct Ray {
    pub eye: [f32; 3],
    pub direction: [f32; 3],
    pub surface: Option<WorldHit>,
}

pub(super) fn trace(
    map: &Grid,
    feet: [f32; 3],
    yaw: f32,
    pitch: f32,
    water: impl FnMut(WorldHit) -> bool,
) -> Option<Ray> {
    if !feet.iter().all(|v| v.is_finite()) || !PlayerInput::valid_view(yaw, pitch) {
        return None;
    }
    let eye = [feet[0], feet[1] + EYE_HEIGHT, feet[2]];
    let direction = [
        yaw.sin() * pitch.cos(),
        pitch.sin(),
        -yaw.cos() * pitch.cos(),
    ];
    if !exa_model::valid_position(eye) {
        return None;
    }
    let mut closest = None;
    let mut distance = BLOCK_REACH + 1e-5;
    let end = std::array::from_fn(|i| eye[i] + direction[i] * BLOCK_REACH);
    for device in map.equipment.candidates(eye, end) {
        if !ray_box(eye, direction, bounds(device)).is_some_and(|(t, _)| t < distance) {
            continue;
        }
        for bounds in collision_boxes(device) {
            if let Some((t, normal)) = ray_box(eye, direction, bounds) {
                if t < distance && t <= BLOCK_REACH {
                    let size = device.size();
                    let position = std::array::from_fn(|i| {
                        ((eye[i] + direction[i] * (t + 1e-4)).floor() as i32)
                            .clamp(device.origin[i], device.origin[i] + size[i] - 1)
                    });
                    closest = Some(WorldHit {
                        position,
                        normal,
                        equipment: Some(device.id),
                        distance: t,
                    });
                    distance = t;
                }
            }
        }
    }
    let surface =
        trace_terrain(map, eye, direction, distance.min(BLOCK_REACH), water, None).or(closest);
    Some(Ray {
        eye,
        direction,
        surface,
    })
}

/// DDA visits cells in entry order. Intersect individual parts inside a
/// furniture cell, continuing through gaps to the next cell or equipment.
pub(super) fn terrain_hit(
    map: &Grid,
    eye: [f32; 3],
    direction: [f32; 3],
    reach: f32,
    water: bool,
    ignored: Option<[i32; 3]>,
) -> Option<WorldHit> {
    trace_terrain(map, eye, direction, reach, |_| water, ignored)
}

fn trace_terrain(
    map: &Grid,
    eye: [f32; 3],
    direction: [f32; 3],
    reach: f32,
    mut water: impl FnMut(WorldHit) -> bool,
    ignored: Option<[i32; 3]>,
) -> Option<WorldHit> {
    let mut cell = eye.map(|v| v.floor() as i32);
    let step = direction.map(|v| if v >= 0.0 { 1 } else { -1 });
    let delta = direction.map(|v| {
        if v.abs() < 1e-7 {
            f32::INFINITY
        } else {
            1.0 / v.abs()
        }
    });
    let mut next: [f32; 3] = std::array::from_fn(|i| {
        if delta[i].is_infinite() {
            f32::INFINITY
        } else {
            ((cell[i] + i32::from(step[i] > 0)) as f32 - eye[i]) / direction[i]
        }
    });
    let mut normal = [0; 3];
    let mut t = 0.0;
    while t <= reach {
        let block = map.get(cell);
        if Some(cell) != ignored && block != AIR {
            let hit = if let Some(parts) = exa_model::furniture::block_parts(block) {
                parts
                    .iter()
                    .filter_map(|part| {
                        let (min, max) = part.bounds_at(cell);
                        ray_box(eye, direction, CollisionBox { min, max })
                    })
                    .filter(|(d, _)| *d <= reach)
                    .min_by(|a, b| a.0.total_cmp(&b.0))
            } else {
                Some((t, normal))
            };
            if let Some((distance, normal)) = hit {
                let hit = WorldHit {
                    position: cell,
                    normal,
                    equipment: None,
                    distance,
                };
                if block != WATER || water(hit) {
                    return Some(hit);
                }
            }
        }
        let axis = (0..3).min_by(|&a, &b| next[a].total_cmp(&next[b]))?;
        t = next[axis];
        cell[axis] += step[axis];
        normal = [0; 3];
        normal[axis] = -step[axis];
        next[axis] += delta[axis];
    }
    None
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::{overlaps_grid, step_player_in_grid};
    use exa_model::{block::STONE, player::Body};
    fn device(kind: EquipmentKind, origin: [i32; 3], axis: u8) -> Equipment {
        Equipment {
            id: 1,
            revision: 0,
            kind,
            origin,
            axis,
            contents: vec![],
            internal_energy_j: 0.0,
            enabled: false,
            unit_enabled: false,
            utility: kind.initial_utility(),
            opening: 1.0,
            pump_reversed: false,
            pipe_ends: None,
            tank_size: None,
            column_design: None,
            thermal: kind.has_thermal_control().then(Default::default),
            reading: None,
        }
    }
    #[test]
    fn indexed_footprints_are_unique_and_track_replacement_and_mutation() {
        let mut grid = Grid::unknown();
        let store = &mut grid.equipment;
        let mut tank = device(EquipmentKind::Tank, [-1, 1, -17], 0);
        store.insert(1, tank.clone());
        let mut remote = device(EquipmentKind::Pipe, [64, 1, 0], 0);
        remote.id = 2;
        store.insert(2, remote);
        let keys = [[-1, -2], [-1, -1], [0, -2], [0, -1]];
        for key in keys {
            assert_eq!(store.in_columns([key]).collect::<Vec<_>>(), vec![&tank]);
        }
        assert_eq!(store.in_columns(keys).count(), 1);
        assert_eq!(store.at_cell([0, 3, -16]).count(), 1);
        assert_eq!(store.at_cell([0, 4, -16]).count(), 0);
        let copy = store.clone();
        tank.origin = [15, 1, 15];
        store.insert(1, tank.clone());
        assert_eq!(copy.in_columns(keys).count(), 1);
        assert_eq!(store.in_columns(keys).count(), 0);
        assert_eq!(store.at_cell([16, 1, 16]).next(), Some(&tank));
        store.get_mut(&1).unwrap().origin = [-33, 1, 15];
        assert_eq!(store.at_cell([16, 1, 16]).count(), 0);
        assert_eq!(store.at_cell([-32, 1, 16]).count(), 1);
        store.remove(&1);
        assert_eq!(store.at_cell([-32, 1, 16]).count(), 0);
        store.replace([(1, tank)].into_iter().collect());
        assert_eq!(store.in_columns([[4, 0]]).count(), 0);
        assert_eq!(store.at_cell([16, 1, 16]).count(), 1);
        store.clear();
        assert_eq!(store.at_cell([16, 1, 16]).count(), 0);
    }

    #[test]
    fn indexed_ports_include_both_sides_of_a_seam_and_same_cell_racks() {
        let mut map = Grid::unknown();
        let store = &mut map.equipment;
        let left = device(EquipmentKind::Pipe, [-17, 1, 0], 0);
        let mut right = device(EquipmentKind::Pipe, [-16, 1, 0], 0);
        right.id = 2;
        store.insert(1, left.clone());
        store.insert(2, right.clone());
        assert!(store.port_connected(1, ports(&left)[1]));
        assert!(store.port_connected(2, ports(&right)[0]));
        let mut rack = device(EquipmentKind::PipeRack, left.origin, 0);
        rack.id = 3;
        assert!(!store.conflicts(&rack));
        store.insert(3, rack.clone());
        assert_eq!(store.at_cell(left.origin).count(), 2);
        assert!(store.conflicts(&rack));
        assert!(store.conflicts(&left));
        store.remove(&1);
        assert!(!store.conflicts(&left));
        assert!(!store.port_connected(2, ports(&right)[0]));
        assert!(store.conflicts(&device(EquipmentKind::Pipe, left.origin, 1)));
    }

    #[test]
    fn utility_cells_are_solid_exclusive_and_have_no_fluid_connections() {
        for kind in [
            EquipmentKind::Generator,
            EquipmentKind::Cable,
            EquipmentKind::WaterIntake,
            EquipmentKind::WaterPurifier,
        ] {
            let mut grid = Grid::unknown();
            grid.apply_chunk([-16, 0, -16], &vec![AIR; 4096]);
            let origin = [-3, 1, -3];
            let d = device(kind, origin, 0);
            assert!(d.valid() && d.is_empty() && kind.is_utility());
            assert_eq!(kind.axis_count(), 1);
            assert_eq!(occupied_cells(&d), [origin]);
            assert!(ports(&d).is_empty());
            let envelope = bounds(&d);
            for b in collision_boxes(&d) {
                assert!((0..3).all(|i| b.min[i] >= envelope.min[i]
                    && b.min[i] < b.max[i]
                    && b.max[i] <= envelope.max[i]));
            }
            grid.equipment.insert(d.id, d);
            assert!(overlaps_grid([-2.5, 1.0, -2.5], &grid));
            assert!(grid
                .equipment
                .conflicts(&device(EquipmentKind::PipeRack, origin, 0)));
            assert!(grid
                .equipment
                .conflicts(&device(EquipmentKind::Pipe, origin, 0)));
            assert!(!grid
                .equipment
                .conflicts(&device(EquipmentKind::Tank, [-2, 1, -3], 0)));
            let hit = target(&grid, [-2.5, 1.5 - crate::EYE_HEIGHT, -0.5], 0.0, 0.0).unwrap();
            assert_eq!(hit.equipment, Some(1));
            assert_eq!(placement_origin(hit, EquipmentKind::Cable), [-3, 1, -2]);
        }
    }

    #[test]
    fn ports_and_occupancy_work_across_negative_chunk_boundaries() {
        let tank = device(EquipmentKind::Tank, [-1, 1, -1], 0);
        assert_eq!(occupied_cells(&tank).len(), 12);
        assert!(occupied_cells(&tank).contains(&[0, 3, 0]));
        let pipe = device(EquipmentKind::Pipe, [1, 1, -1], 0);
        assert!(connected(ports(&tank)[1], ports(&pipe)[0]));
        assert!(!connected(
            ports(&tank)[1],
            ports(&device(EquipmentKind::Pipe, [1, 1, -1], 1))[0]
        ));
    }

    #[test]
    fn reflux_devices_expose_distinct_grid_ports_inside_shared_geometry() {
        for kind in [
            EquipmentKind::RefluxColumn,
            EquipmentKind::Condenser,
            EquipmentKind::Reboiler,
            EquipmentKind::Tee,
        ] {
            for axis in 0..kind.axis_count() {
                for diameter in [2, 6] {
                    let mut d = device(kind, [-17, 16, -17], axis);
                    d.column_design = kind.is_column().then(|| ColumnDesign {
                        diameter,
                        ..Default::default()
                    });
                    assert!(d.valid());
                    let ps = ports(&d);
                    if kind == EquipmentKind::RefluxColumn {
                        let mut legacy = d.clone();
                        legacy.kind = EquipmentKind::Column;
                        assert_eq!(&ps[..3], ports(&legacy).as_slice());
                    }
                    assert_eq!(
                        ps.len(),
                        match kind {
                            EquipmentKind::RefluxColumn | EquipmentKind::Reboiler => 5,
                            EquipmentKind::Condenser => 4,
                            _ => 3,
                        }
                    );
                    let boxes = collision_boxes(&d);
                    let envelope = bounds(&d);
                    for b in &boxes {
                        assert!((0..3)
                            .all(|i| b.min[i] >= envelope.min[i] && b.max[i] <= envelope.max[i]));
                    }
                    let mut grid = Grid::unknown();
                    grid.equipment.insert(d.id, d.clone());
                    for (index, p) in ps.iter().enumerate() {
                        assert_eq!(p.id as usize, index);
                        assert!(ps[..index].iter().all(|other| other.position != p.position));
                        let along = p.normal.iter().position(|n| *n != 0).unwrap();
                        for (i, coord) in p.position.iter().enumerate() {
                            assert_eq!(coord.fract().abs(), if i == along { 0.0 } else { 0.5 });
                        }
                        let inside =
                            std::array::from_fn(|i| p.position[i] - p.normal[i] as f32 * 0.001);
                        assert!(
                            boxes.iter().any(|b| b.contains(inside)),
                            "{kind:?} {axis} {p:?}"
                        );
                        let anchor = exa_model::PipeAnchor {
                            id: d.id,
                            revision: d.revision,
                            port: p.id,
                        };
                        let cell = crate::pipe_route::anchor_cell(&grid, anchor).unwrap();
                        let neighbour = device(EquipmentKind::Pipe, cell, along as u8);
                        assert!(ports(&neighbour)
                            .into_iter()
                            .any(|other| connected(*p, other)));
                    }
                    assert!(crate::pipe_route::anchor_cell(
                        &grid,
                        exa_model::PipeAnchor {
                            id: d.id,
                            revision: d.revision,
                            port: ps.len() as u8
                        }
                    )
                    .is_err());
                }
            }
        }
        let arrangements: std::collections::BTreeSet<_> = (0..12)
            .map(|axis| {
                let mut faces = tee_faces(axis);
                faces.sort_unstable();
                faces
            })
            .collect();
        assert_eq!(arrangements.len(), 12);
    }

    #[test]
    fn columns_have_three_separate_grid_ports_and_bounded_collision_for_every_size() {
        for diameter in 2..=6 {
            for trays in [2, 12] {
                for feed_tray in [1, trays] {
                    let mut d = device(EquipmentKind::Column, [-17, 16, -17], 0);
                    let mut design = ColumnDesign {
                        diameter,
                        ..Default::default()
                    };
                    design.spec.trays = trays;
                    design.spec.feed_tray = feed_tray;
                    d.column_design = Some(design.clone());
                    assert!(d.valid());
                    let ps = ports(&d);
                    assert_eq!(ps.len(), 3);
                    assert_eq!(
                        ps.iter().map(|p| p.circuit).collect::<Vec<_>>(),
                        vec![0, 1, 2]
                    );
                    assert_eq!(ps[0].normal, [-1, 0, 0]);
                    assert_eq!(ps[1].normal, [1, 0, 0]);
                    assert_eq!(ps[2].normal, [1, 0, 0]);
                    assert!(ps[1].position[1] > ps[0].position[1]);
                    assert!(ps[0].position[1] > ps[2].position[1]);
                    let b = bounds(&d);
                    let boxes = collision_boxes(&d);
                    for shape in &boxes {
                        assert!(
                            (0..3).all(|i| shape.min[i] >= b.min[i] && shape.max[i] <= b.max[i])
                        );
                    }
                    for p in &ps {
                        assert_eq!(p.position[1].fract(), 0.5);
                        assert_eq!(p.position[2].fract().abs(), 0.5);
                        // Ports lie on the outside face. Occupancy is half-open,
                        // so the +X face itself is not an interior point. Check
                        // actual aiming from outside as well as solid interior.
                        let inward =
                            std::array::from_fn(|i| p.position[i] - p.normal[i] as f32 * 0.001);
                        assert!(boxes.iter().any(|shape| shape.contains(inward)));
                        let eye = std::array::from_fn(|i| p.position[i] + p.normal[i] as f32);
                        let direction = p.normal.map(|v| -(v as f32));
                        assert!(boxes.iter().any(|shape| ray_box(eye, direction, *shape)
                            .is_some_and(|(distance, normal)| (distance - 1.0).abs() < 1e-5
                                && normal == p.normal)));
                    }
                    assert_eq!(
                        occupied_cells(&d).len(),
                        usize::from(diameter).pow(2) * (usize::from(trays) + 2)
                    );
                    for face in 0..6 {
                        let normal = face_normal(face).unwrap();
                        let hit = WorldHit {
                            position: [-1, 30, -1],
                            normal,
                            equipment: None,
                            distance: 1.0,
                        };
                        let placed = placement_origin_configured(
                            hit,
                            EquipmentKind::Column,
                            None,
                            Some(&design),
                        );
                        let a = usize::from(face / 2);
                        assert_eq!(
                            placed[a],
                            if face % 2 == 0 {
                                hit.position[a] - design.size()[a]
                            } else {
                                hit.position[a] + 1
                            }
                        );
                    }
                }
            }
        }
    }
    #[test]
    fn parametric_tanks_share_bounded_geometry_and_grid_aligned_nozzles() {
        for kind in [EquipmentKind::Tank, EquipmentKind::Vessel] {
            let legacy = device(kind, [-17, 1, -17], 0);
            let mut explicit = legacy.clone();
            explicit.tank_size = Some(TankSize::default());
            assert_eq!(collision_boxes(&legacy), collision_boxes(&explicit));
            assert_eq!(ports(&legacy), ports(&explicit));
            assert_eq!(
                tank_capacity_m3(&legacy),
                std::f64::consts::PI * 0.9 * 0.9 * 2.8
            );
            assert_eq!(tank_centroid_height_m(&legacy), 1.4);
            assert_eq!(
                tank_capacity_for_size(TankSize::default()),
                tank_capacity_m3(&legacy)
            );
            for diameter in 2..=6 {
                for height in 3..=12 {
                    let size = TankSize { diameter, height };
                    explicit.tank_size = Some(size);
                    let radius = f64::from(diameter) / 2.0 - 0.1;
                    let expected =
                        std::f64::consts::PI * radius * radius * (f64::from(height) - 0.2);
                    assert_eq!(tank_capacity_for_size(size), expected);
                    assert_eq!(process_capacity_m3(&explicit), expected);
                    let extent = bounds(&explicit);
                    assert_eq!(
                        occupied_cells(&explicit).len(),
                        usize::from(diameter).pow(2) * usize::from(height)
                    );
                    for shape in collision_boxes(&explicit) {
                        assert!((0..3).all(
                            |i| shape.min[i] >= extent.min[i] && shape.max[i] <= extent.max[i]
                        ));
                    }
                    for port in ports(&explicit) {
                        let cell = [
                            if port.id == 0 {
                                -18
                            } else {
                                -17 + i32::from(diameter)
                            },
                            1,
                            -17 + i32::from((diameter - 1) / 2),
                        ];
                        let pipe = device(EquipmentKind::Pipe, cell, 0);
                        assert!(connected(port, ports(&pipe)[usize::from(1 - port.id)]));
                        let mut inside = port.position;
                        inside[0] -= port.normal[0] as f32 * 0.01;
                        assert!(collision_boxes(&explicit)
                            .iter()
                            .any(|shape| shape.contains(inside)));
                    }
                }
            }
        }
        let hit = WorldHit {
            position: [-1, 7, -1],
            normal: [-1, 0, 0],
            equipment: None,
            distance: 1.0,
        };
        assert_eq!(
            placement_origin_sized(
                hit,
                EquipmentKind::Tank,
                Some(TankSize {
                    diameter: 6,
                    height: 12
                })
            ),
            [-7, 7, -1]
        );
    }
    #[test]
    fn exchanger_ports_keep_two_independent_channels_and_full_footprint() {
        let exchanger = device(EquipmentKind::HeatExchanger, [-1, 5, -1], 0);
        assert!(exchanger.valid());
        assert_eq!(occupied_cells(&exchanger).len(), 6);
        let p = ports(&exchanger);
        assert_eq!(p.len(), 4);
        for circuit in 0..2 {
            for end in 0..2 {
                let port = p[circuit * 2 + end];
                assert_eq!(usize::from(port.id), circuit * 2 + end);
                assert_eq!(usize::from(port.circuit), circuit);
                let pipe = device(
                    EquipmentKind::Pipe,
                    [if end == 0 { -2 } else { 1 }, 5, -1 + circuit as i32 * 2],
                    0,
                );
                assert!(connected(port, ports(&pipe)[1 - end]));
                assert!(collision_boxes(&exchanger).iter().any(|bounds| {
                    let mut inside = port.position;
                    inside[0] -= port.normal[0] as f32 * 0.01;
                    bounds.contains(inside)
                }));
            }
        }
        let vessel = device(EquipmentKind::Vessel, [-4, 5, -1], 0);
        assert!(vessel.valid());
        assert_eq!(ports(&vessel).len(), 2);
        assert_eq!(occupied_cells(&vessel).len(), 12);
        assert!(connected(
            ports(&vessel)[1],
            ports(&device(EquipmentKind::Pipe, [-2, 5, -1], 0))[0]
        ));
    }
    #[test]
    fn pump_valve_collision_and_ports_rotate_together() {
        for kind in [EquipmentKind::Pump, EquipmentKind::Valve] {
            for axis in 0..3 {
                let d = device(kind, [-1, 5, 2], axis);
                assert!(d.valid());
                assert_eq!(occupied_cells(&d).len(), 1);
                assert_eq!(collision_boxes(&d).len(), 2);
                let p = ports(&d);
                let mut next = d.clone();
                next.origin[axis as usize] += 1;
                assert!(connected(p[1], ports(&next)[0]));
                assert_eq!(p[1].normal[axis as usize], 1);
                assert!(collision_boxes(&d)
                    .iter()
                    .any(|b| b.contains([-0.5, 5.5, 2.5])));
            }
        }
    }

    #[test]
    fn all_twelve_elbows_and_three_straights_expose_only_their_saved_faces() {
        let mut elbows = 0;
        let mut straights = 0;
        for first in 0..6 {
            for second in first + 1..6 {
                let mut pipe = device(EquipmentKind::Pipe, [-1, 6, -1], 0);
                pipe.pipe_ends = Some([first, second]);
                assert!(pipe.valid());
                let p = ports(&pipe);
                assert_eq!(p.len(), 2);
                for (id, face) in [first, second].into_iter().enumerate() {
                    let normal = face_normal(face).unwrap();
                    assert_eq!(p[id].normal, normal);
                    assert_eq!(usize::from(p[id].id), id);
                    let mut neighbour = device(
                        EquipmentKind::Pipe,
                        std::array::from_fn(|i| pipe.origin[i] + normal[i]),
                        face / 2,
                    );
                    neighbour.id = 2;
                    assert_eq!(
                        ports(&neighbour)
                            .into_iter()
                            .filter(|other| connected(p[id], *other))
                            .count(),
                        1
                    );
                }
                let geometry = collision_boxes(&pipe);
                assert!(geometry
                    .iter()
                    .any(|bounds| bounds.contains([-0.5, 6.5, -0.5])));
                assert!(!geometry
                    .iter()
                    .any(|bounds| bounds.contains([-0.95, 6.05, -0.95])));
                for unused in (0..6).filter(|face| *face != first && *face != second) {
                    let normal = face_normal(unused).unwrap();
                    let neighbour = device(
                        EquipmentKind::Pipe,
                        std::array::from_fn(|i| pipe.origin[i] + normal[i]),
                        unused / 2,
                    );
                    assert!(!p.iter().any(|port| ports(&neighbour)
                        .into_iter()
                        .any(|other| connected(*port, other))));
                }
                if first ^ 1 == second {
                    straights += 1;
                } else {
                    elbows += 1;
                }
            }
        }
        assert_eq!((elbows, straights), (12, 3));
    }

    #[test]
    fn placement_keeps_tanks_and_pipes_adjacent_on_all_six_faces() {
        for base_kind in [
            EquipmentKind::Tank,
            EquipmentKind::Pipe,
            EquipmentKind::Vessel,
            EquipmentKind::HeatExchanger,
        ] {
            let base = device(base_kind, [-1, 10, -1], 0);
            let occupied = occupied_cells(&base);
            for kind in [
                EquipmentKind::Tank,
                EquipmentKind::Pipe,
                EquipmentKind::Vessel,
                EquipmentKind::HeatExchanger,
            ] {
                for axis in 0..3 {
                    for sign in [-1, 1] {
                        let mut position = base.origin;
                        if sign > 0 {
                            position[axis] += base.kind.size()[axis] - 1;
                        }
                        let mut normal = [0; 3];
                        normal[axis] = sign;
                        let hit = WorldHit {
                            position,
                            normal,
                            equipment: Some(base.id),
                            distance: 1.0,
                        };
                        let placed = device(kind, placement_origin(hit, kind), 0);
                        assert!(placed.valid());
                        assert!(
                            occupied_cells(&placed)
                                .iter()
                                .all(|p| !occupied.contains(p)),
                            "{base_kind:?} -> {kind:?} face {normal:?}: {:?}",
                            placed.origin
                        );
                        if sign < 0 {
                            assert_eq!(placed.origin[axis] + kind.size()[axis], base.origin[axis]);
                        } else {
                            assert_eq!(
                                placed.origin[axis],
                                base.origin[axis] + base.kind.size()[axis]
                            );
                        }
                        for other in (0..3).filter(|i| *i != axis) {
                            assert_eq!(placed.origin[other], position[other]);
                        }
                    }
                }
            }
        }
    }
    #[test]
    fn picking_uses_nearest_shape_and_unknown_space_blocks_it() {
        let mut map = Grid::empty();
        map.equipment
            .insert(1, device(EquipmentKind::Tank, [5, 1, 5], 0));
        let feet = [6.0, 1.0, 9.0];
        assert_eq!(target(&map, feet, 0.0, 0.0).unwrap().equipment, Some(1));
        map.set([6, 2, 7], STONE);
        assert_eq!(target(&map, feet, 0.0, 0.0).unwrap().equipment, None);
        map.set([6, 2, 7], AIR);
        map.blocks.remove(&[0, 0, 0]);
        assert!(target(&map, feet, 0.0, 0.0).is_none());
    }

    #[test]
    fn pipe_ray_passes_its_empty_corner_and_cannot_cross_an_unknown_column() {
        let mut map = Grid::empty();
        map.equipment
            .insert(1, device(EquipmentKind::Pipe, [5, 1, 5], 1));
        map.set([5, 1, 4], STONE);
        assert_eq!(
            target(&map, [5.05, 0.0, 7.0], 0.0, 0.0).unwrap().equipment,
            None
        );
        assert_eq!(
            target(&map, [5.5, 0.0, 7.0], 0.0, 0.0).unwrap().equipment,
            Some(1)
        );
        let mut unknown = Grid::unknown();
        unknown.apply_chunk([0, 0, 0], &vec![AIR; 4096]);
        unknown
            .equipment
            .insert(1, device(EquipmentKind::Pipe, [17, 1, 5], 1));
        assert!(target(&unknown, [14.5, 0.0, 5.5], std::f32::consts::FRAC_PI_2, 0.0).is_none());
        unknown.apply_chunk([16, 0, 0], &vec![AIR; 4096]);
        assert_eq!(
            target(&unknown, [14.5, 0.0, 5.5], std::f32::consts::FRAC_PI_2, 0.0)
                .unwrap()
                .equipment,
            Some(1)
        );
    }
    #[test]
    fn pipe_has_passable_space_and_blocks_its_actual_shape() {
        let mut map = Grid::empty();
        map.equipment
            .insert(1, device(EquipmentKind::Pipe, [5, 1, 5], 1));
        assert!(!overlaps_grid([5.01, 1.0, 5.01], &map));
        assert!(overlaps_grid([5.5, 1.0, 5.5], &map));
        let mut body = Body {
            position: [4.5, 1.0, 5.5],
            ..Default::default()
        };
        for _ in 0..20 {
            step_player_in_grid(
                &mut body,
                PlayerInput {
                    strafe: 1.0,
                    ..Default::default()
                },
                true,
                &map,
                &[],
            );
        }
        assert!(body.position[0] < 5.087, "{body:?}");
        assert!(!overlaps_grid(body.position, &map));
        map.equipment
            .insert(1, device(EquipmentKind::Tank, [5, 1, 5], 0));
        assert!(!overlaps_grid([5.0, 1.0, 5.0], &map));
        assert!(overlaps_grid([6.0, 1.0, 6.0], &map));
    }
}
