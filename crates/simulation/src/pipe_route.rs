//! Bounded pipe planning and the identical structural checks used by authority.
//! The client searches known terrain. The server accepts only a complete checked
//! proposal; actor overlap, inventory and the player session are server concerns.
mod path;
mod search;
#[cfg(test)]
mod tests;

use crate::{
    equipment,
    grid::Grid,
    targeting::{frontier::Obstacles, ViewRay},
};
use exa_model::{block::AIR, EquipmentKind, PipeAnchor, BLOCK_REACH, MAX_PIPE_ROUTE};
use path::Room;

pub const MAX_ROUTE_EXPANSIONS: usize = 8192;
type Cell = [i32; 3];

/// Both planning and authority must check a retained anchor against the live grid.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum AnchorError {
    Unloaded,
    Changed,
    MissingPort,
    Connected,
}

impl AnchorError {
    fn hint(self) -> &'static str {
        match self {
            Self::Unloaded => "pipe anchor is no longer loaded",
            Self::Changed => "pipe anchor revision changed",
            Self::MissingPort => "pipe anchor has no such port",
            Self::Connected => "pipe anchor is already connected",
        }
    }
}

/// Return the open, revision-matched port. Caller-specific range and sight checks
/// are independent of the connection and the adjacent cell's build limits.
pub fn anchor_port(
    grid: &Grid,
    anchor: PipeAnchor,
) -> Result<equipment::EquipmentPort, AnchorError> {
    let device = grid
        .equipment
        .get(&anchor.id)
        .ok_or(AnchorError::Unloaded)?;
    if device.revision != anchor.revision {
        return Err(AnchorError::Changed);
    }
    let port = equipment::ports(device)
        .into_iter()
        .find(|p| p.id == anchor.port)
        .ok_or(AnchorError::MissingPort)?;
    if grid.equipment.port_connected(anchor.id, port) {
        return Err(AnchorError::Connected);
    }
    Ok(port)
}

/// Resolve a visible, outward-facing, unconnected port on the device actually
/// hit by the shared world ray. Seeing a vessel does not expose its hidden back port.
pub fn resolve_anchor(
    grid: &Grid,
    feet: [f32; 3],
    yaw: f32,
    pitch: f32,
) -> Result<PipeAnchor, String> {
    resolve_anchor_with_obstacles(grid, feet, yaw, pitch, Obstacles::default())
}

/// Supply blockers for both the crosshair and the segment to the selected
/// port. A visible part of the device need not be close to its best port.
pub fn resolve_anchor_with_obstacles(
    grid: &Grid,
    feet: [f32; 3],
    yaw: f32,
    pitch: f32,
    obstacles: Obstacles<'_>,
) -> Result<PipeAnchor, String> {
    let missing = "no loaded pipe anchor in sight";
    let ray = ViewRay::for_terrain(feet, yaw, pitch).ok_or(missing)?;
    let hit = equipment::ray_target(grid, ray, false, obstacles).ok_or(missing)?;
    let id = hit
        .equipment
        .ok_or("aim at an equipment port or an open pipe end")?;
    let device = &grid.equipment[&id];
    let ViewRay { eye, direction } = ray;
    let point: [f32; 3] = std::array::from_fn(|i| eye[i] + direction[i] * hit.distance);
    let (_, port) = equipment::ports(device)
        .into_iter()
        .filter_map(|port| {
            let delta: [f32; 3] = std::array::from_fn(|i| eye[i] - port.position[i]);
            let distance: f32 = delta.iter().map(|v| v * v).sum();
            let outward: f32 = (0..3).map(|i| delta[i] * port.normal[i] as f32).sum();
            if distance > BLOCK_REACH * BLOCK_REACH
                || outward < -0.001
                || grid.equipment.port_connected(id, port)
            {
                return None;
            }
            let score: f32 = (0..3).map(|i| (point[i] - port.position[i]).powi(2)).sum();
            Some((score, port))
        })
        .min_by(|a, b| a.0.total_cmp(&b.0).then(a.1.id.cmp(&b.1.id)))
        .ok_or("no visible free port within reach")?;
    // Check after ranking: a new blocker must not silently switch ports.
    if !obstacles.is_empty() && obstacles.blocks_line(eye, port.position) {
        return Err("selected pipe port is obstructed".into());
    }
    Ok(PipeAnchor {
        id,
        revision: device.revision,
        port: port.id,
    })
}

pub fn anchor_cell(grid: &Grid, anchor: PipeAnchor) -> Result<Cell, String> {
    port_cell(anchor_port(grid, anchor).map_err(AnchorError::hint)?)
}

fn port_cell(port: equipment::EquipmentPort) -> Result<Cell, String> {
    let cell = equipment::adjacent_cell(port);
    if !exa_model::valid_voxel(cell) || cell[1] == 0 {
        return Err("pipe anchor faces outside build bounds".into());
    }
    Ok(cell)
}

fn face(normal: [i32; 3]) -> Result<u8, String> {
    (0..6)
        .find(|&f| equipment::face_normal(f) == Some(normal))
        .ok_or_else(|| "pipe route has an invalid face".into())
}
/* The checked direction is computed by the shared path scan.
 * Origin Rust: fn direction(from: Cell, to: Cell) -> Result<u8, String> {
 *     let mut delta = [0; 3];
 *     for i in 0..3 {
 *         delta[i] = to[i]
 *             .checked_sub(from[i])
 *             .ok_or("pipe route step overflows coordinates")?;
 *     }
 *     face(delta)
 * }
 */

fn room(grid: &Grid, cell: Cell) -> Room {
    if cell[1] == 0 || grid.get(cell) != AIR {
        return Room::Blocked;
    }
    let mut occupants = grid.equipment.at_cell(cell);
    match occupants.next() {
        None => Room::Free,
        Some(d) if d.kind == EquipmentKind::PipeRack && occupants.next().is_none() => Room::Rack,
        Some(_) => Room::Blocked,
    }
}

fn endpoints(
    grid: &Grid,
    start: PipeAnchor,
    end: PipeAnchor,
) -> Result<(Cell, u8, Cell, u8), String> {
    if start.id == end.id {
        return Err("choose ports on two different devices".into());
    }
    // Both port errors take precedence over either build cell being out of bounds.
    let a = anchor_port(grid, start).map_err(AnchorError::hint)?;
    let b = anchor_port(grid, end).map_err(AnchorError::hint)?;
    let a_cell = port_cell(a)?;
    let b_cell = port_cell(b)?;
    Ok((
        a_cell,
        face(a.normal.map(|n| -n))?,
        b_cell,
        face(b.normal.map(|n| -n))?,
    ))
}

/// Check a complete path and return canonical face pairs, one per new pipe.
pub fn validate(
    grid: &Grid,
    start: PipeAnchor,
    end: PipeAnchor,
    cells: &[Cell],
) -> Result<Vec<[u8; 2]>, String> {
    if cells.is_empty() || cells.len() > MAX_PIPE_ROUTE {
        return Err("pipe route must contain 1 to 32 new pipe cells".into());
    }
    let (a, enter, b, leave) = endpoints(grid, start, end)?;
    /* Separate spatial queries from the bounded, verified path scan.
     * Origin Rust: if cells.first() != Some(&a) || cells.last() != Some(&b) {
     *         return Err("pipe route no longer matches its endpoints".into());
     *     }
     *     let mut seen = BTreeSet::new();
     *     let mut result = Vec::with_capacity(cells.len());
     *     for (i, &cell) in cells.iter().enumerate() {
     *         if !exa_model::valid_voxel(cell) || !seen.insert(cell) {
     *             return Err("pipe route repeats a cell or exceeds world bounds".into());
     *         }
     *         let mut ends = [
     *             if i == 0 {
     *                 enter
     *             } else {
     *                 direction(cell, cells[i - 1])?
     *             },
     *             if i + 1 == cells.len() {
     *                 leave
     *             } else {
     *                 direction(cell, cells[i + 1])?
     *             },
     *         ];
     *         if ends[0] == ends[1] {
     *             return Err("pipe route folds back through the same face".into());
     *         }
     *         ends.sort_unstable();
     *         if !admits(room(grid, cell), ends) {
     *             return Err("pipe route is blocked, unknown, or crosses a rack vertically".into());
     *         }
     *         result.push(ends);
     *     }
     *     Ok(result)
     */
    let rooms: Vec<_> = cells
        .iter()
        .map(|&cell| exa_model::valid_voxel(cell).then(|| room(grid, cell)))
        .collect();
    path::check(cells, &rooms, a, enter, b, leave).map_err(String::from)
}

struct CheckedRoute {
    cells: Vec<Cell>,
    faces: Vec<[u8; 2]>,
}

/// Deterministic six-neighbour A*. It never loads terrain and refuses to search
/// beyond its cell and expansion budgets. A one-point rack carries only horizontal arms.
pub fn plan(grid: &Grid, start: PipeAnchor, end: PipeAnchor) -> Result<Vec<Cell>, String> {
    Ok(search::plan(grid, start, end)?.cells)
}

/// Plan a preview with the canonical faces from the same checked route.
pub fn plan_segments(
    grid: &Grid,
    start: PipeAnchor,
    end: PipeAnchor,
) -> Result<Vec<(Cell, [u8; 2])>, String> {
    let CheckedRoute { cells, faces } = search::plan(grid, start, end)?;
    Ok(cells.into_iter().zip(faces).collect())
}
