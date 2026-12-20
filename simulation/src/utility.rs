//! Read-only water connections for placement previews and industrial steps.
use crate::grid::Grid;
use exa_model::{
    block::{AIR, WATER},
    valid_voxel, EquipmentKind,
};

mod transfer;
pub use transfer::{TransferCandidate, TransferChange, TransferError, TransferRequest};

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct WaterConnection {
    pub tank_id: u64,
    /// A real water voxel for an intake. Purifiers draw only from the tank.
    pub source: Option<[i32; 3]>,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum WaterConnectionError {
    WrongKind,
    OutOfBounds,
    UnknownArea,
    MissingTank,
    AmbiguousTank,
    MissingWater,
}

/// Pass the current machine's kind and origin, or a proposed legal placement.
/// This checks neither placement nor operating state. Recompute after edits.
pub fn water_connection(
    grid: &Grid,
    kind: EquipmentKind,
    origin: [i32; 3],
) -> Result<WaterConnection, WaterConnectionError> {
    use WaterConnectionError::*;
    if !matches!(
        kind,
        EquipmentKind::WaterIntake | EquipmentKind::WaterPurifier
    ) {
        return Err(WrongKind);
    }
    if !valid_voxel(origin) {
        return Err(OutOfBounds);
    }
    if grid.get(origin) == 255 {
        return Err(UnknownArea);
    }

    let mut tank = None;
    let mut unknown = false;
    for cell in sides(origin) {
        if grid.get(cell) == 255 {
            unknown = true;
            continue;
        }
        for device in grid.equipment.at_cell(cell) {
            if device.kind == EquipmentKind::Tank && device.origin[1] == origin[1] {
                if tank.is_some_and(|id| id != device.id) {
                    return Err(AmbiguousTank);
                }
                tank = Some(device.id);
            }
        }
    }
    // A missing section can hide another tank, even with one known match.
    if unknown {
        return Err(UnknownArea);
    }
    let tank_id = tank.ok_or(MissingTank)?;
    let source = if kind == EquipmentKind::WaterIntake {
        Some(intake_source(grid, origin)?)
    } else {
        None
    };
    Ok(WaterConnection { tank_id, source })
}

fn sides([x, y, z]: [i32; 3]) -> impl Iterator<Item = [i32; 3]> {
    [[x - 1, y, z], [x + 1, y, z], [x, y, z - 1], [x, y, z + 1]]
        .into_iter()
        .filter(|&cell| valid_voxel(cell))
}

/// Prefer directly below, then level water, then exposed bank water.
/// An unknown lower cell matters only if no reachable water is known.
fn intake_source(grid: &Grid, origin: [i32; 3]) -> Result<[i32; 3], WaterConnectionError> {
    let [x, y, z] = origin;
    let direct = std::iter::once([x, y - 1, z]);
    let bank = sides(origin)
        .filter(|&cell| grid.get(cell) == AIR && grid.equipment.at_cell(cell).next().is_none())
        .map(|[x, y, z]| [x, y - 1, z]);
    let mut error = WaterConnectionError::MissingWater;
    for cell in direct
        .chain(sides(origin))
        .chain(bank)
        .filter(|&cell| valid_voxel(cell))
    {
        match grid.get(cell) {
            WATER => return Ok(cell),
            255 => error = WaterConnectionError::UnknownArea,
            _ => {}
        }
    }
    Err(error)
}

#[cfg(test)]
mod tests;
