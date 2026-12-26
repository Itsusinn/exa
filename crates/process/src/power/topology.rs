use super::{check_id, Connection, Grid, PowerError, PowerNode, PowerRole};
use exa_model::{valid_voxel, MAX_EQUIPMENT};
use std::collections::BTreeMap;

enum Cell {
    Endpoint(Connection),
    UnvisitedCable,
    Cable(u64),
}

pub(super) struct Topology<'a> {
    ordered: BTreeMap<u64, &'a PowerNode>,
    cells: BTreeMap<[i32; 3], Cell>,
    active_axes: [bool; 3],
}

impl<'a> Topology<'a> {
    pub(super) fn build(nodes: &'a [PowerNode]) -> Result<(Self, BTreeMap<u64, Grid>), PowerError> {
        let mut topology = Self::validate(nodes)?;
        let grids = topology.label_cables();
        Ok((topology, grids))
    }

    fn validate(nodes: &'a [PowerNode]) -> Result<Self, PowerError> {
        if nodes.len() > MAX_EQUIPMENT {
            return Err(PowerError::TooManyNodes);
        }
        let mut ordered = BTreeMap::new();
        let mut active_axes = [false; 3];
        let mut cells = BTreeMap::new();
        for node in nodes {
            check_id(node.id)?;
            if ordered.insert(node.id, node).is_some() {
                return Err(PowerError::DuplicateId(node.id));
            }
            if !valid_voxel(node.position) {
                return Err(PowerError::InvalidPosition(node.position));
            }
            // A flat or linear layout has no neighbors along a constant axis.
            for (axis, active) in active_axes.iter_mut().enumerate() {
                *active |= node.position[axis] != nodes[0].position[axis];
            }
            let cell = match node.role {
                PowerRole::Cable => Cell::UnvisitedCable,
                _ => Cell::Endpoint(Connection::Disconnected),
            };
            if cells.insert(node.position, cell).is_some() {
                return Err(PowerError::DuplicatePosition(node.position));
            }
        }
        Ok(Self {
            ordered,
            cells,
            active_axes,
        })
    }

    fn label_cables(&mut self) -> BTreeMap<u64, Grid> {
        let mut grids = BTreeMap::new();
        let mut stack = Vec::new();
        for node in self.ordered.values() {
            if node.role != PowerRole::Cable {
                continue;
            }
            let Some(cell @ Cell::UnvisitedCable) = self.cells.get_mut(&node.position) else {
                continue;
            };
            let grid_id = node.id;
            grids.insert(grid_id, Grid::default());
            *cell = Cell::Cable(grid_id);
            stack.push(node.position);
            while let Some(position) = stack.pop() {
                for next in neighbors(position, self.active_axes) {
                    match self.cells.get_mut(&next) {
                        Some(cell @ Cell::UnvisitedCable) => {
                            *cell = Cell::Cable(grid_id);
                            stack.push(next);
                        }
                        Some(Cell::Endpoint(connection)) => attach(connection, grid_id),
                        _ => {}
                    }
                }
            }
        }
        grids
    }

    pub(super) fn connections(self) -> impl Iterator<Item = (&'a PowerNode, Connection)> {
        self.ordered.into_values().map(move |node| {
            let connection = match self.cells[&node.position] {
                Cell::Endpoint(connection) => connection,
                Cell::Cable(grid_id) => Connection::Connected { grid_id },
                Cell::UnvisitedCable => unreachable!("all cables have been labeled"),
            };
            (node, connection)
        })
    }
}

// A machine can touch several faces of a grid, but never joins grids.
fn attach(connection: &mut Connection, grid_id: u64) {
    let adjacent = Connection::Connected { grid_id };
    if *connection == Connection::Disconnected {
        *connection = adjacent;
    } else if *connection != adjacent {
        *connection = Connection::Ambiguous;
    }
}

// Only called on validated cells, so the one-cell halo fits in i32.
fn neighbors(position: [i32; 3], active_axes: [bool; 3]) -> impl Iterator<Item = [i32; 3]> {
    (0..3)
        .filter(move |&axis| active_axes[axis])
        .flat_map(move |axis| {
            [-1, 1].map(|step| {
                let mut next = position;
                next[axis] += step;
                next
            })
        })
}
