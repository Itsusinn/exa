//! Wired power for one industrial dispatch. Only cables conduct. Rebuild the
//! budget from current facts each dispatch, including after any topology change.
//! Process ports, generator fuel and world publication belong to the caller.

use exa_model::{valid_voxel, MAX_EQUIPMENT};
use std::collections::{BTreeMap, BTreeSet};

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct PowerNode {
    pub id: u64,
    pub position: [i32; 3],
    pub role: PowerRole,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum PowerRole {
    Cable,
    /// Net output available this step, capped by the caller. Zero when off.
    Generator {
        available_mj: u64,
    },
    Load,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Connection {
    Disconnected,
    Ambiguous,
    /// The smallest cable ID in this component. Local to this topology.
    Connected {
        grid_id: u64,
    },
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Demand {
    pub load_id: u64,
    pub energy_mj: u64,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Debit {
    pub grid_id: u64,
    pub generator_id: u64,
    pub energy_mj: u64,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum PowerError {
    TooManyNodes,
    InvalidId(u64),
    DuplicateId(u64),
    InvalidPosition([i32; 3]),
    DuplicatePosition([i32; 3]),
    EmptyRequest,
    TooManyDemands,
    UnknownId(u64),
    NotLoad(u64),
    Disconnected(u64),
    Ambiguous(u64),
    EnergyOverflow,
    InsufficientPower {
        grid_id: u64,
        required_mj: u64,
        available_mj: u64,
    },
}

#[derive(Debug, Default)]
struct Grid {
    remaining_mj: u64,
    // Only suppliers with positive output remain in the allocation order.
    generators: BTreeMap<u64, u64>,
}

#[derive(Debug)]
pub struct PowerBudget {
    connections: BTreeMap<u64, Connection>,
    loads: BTreeSet<u64>,
    grids: BTreeMap<u64, Grid>,
}

fn check_id(id: u64) -> Result<(), PowerError> {
    // Same range as exa_model::Equipment::valid.
    if id == 0 || id > i64::MAX as u64 {
        return Err(PowerError::InvalidId(id));
    }
    Ok(())
}

// Only called on validated cells, so the one-cell halo fits in i32.
fn neighbors([x, y, z]: [i32; 3]) -> [[i32; 3]; 6] {
    [
        [x - 1, y, z],
        [x + 1, y, z],
        [x, y - 1, z],
        [x, y + 1, z],
        [x, y, z - 1],
        [x, y, z + 1],
    ]
}

fn endpoint(position: [i32; 3], cables: &BTreeMap<[i32; 3], u64>) -> Connection {
    let mut adjacent = neighbors(position)
        .into_iter()
        .filter_map(|p| cables.get(&p).copied());
    let Some(grid_id) = adjacent.next() else {
        return Connection::Disconnected;
    };
    if adjacent.any(|id| id != grid_id) {
        Connection::Ambiguous
    } else {
        Connection::Connected { grid_id }
    }
}

impl PowerBudget {
    /// Label cable components in ascending ID order, then attach endpoints.
    /// Supply is checked and pooled independently per grid, in millijoules.
    pub fn new(nodes: &[PowerNode]) -> Result<Self, PowerError> {
        if nodes.len() > MAX_EQUIPMENT {
            return Err(PowerError::TooManyNodes);
        }
        let mut ordered = BTreeMap::new();
        let mut occupied = BTreeSet::new();
        let mut unvisited = BTreeSet::new();
        for node in nodes {
            check_id(node.id)?;
            if ordered.insert(node.id, node).is_some() {
                return Err(PowerError::DuplicateId(node.id));
            }
            if !valid_voxel(node.position) {
                return Err(PowerError::InvalidPosition(node.position));
            }
            if !occupied.insert(node.position) {
                return Err(PowerError::DuplicatePosition(node.position));
            }
            if node.role == PowerRole::Cable {
                unvisited.insert(node.position);
            }
        }

        let mut cables = BTreeMap::new();
        let mut grids = BTreeMap::new();
        let mut stack = Vec::new();
        for node in ordered.values() {
            if !unvisited.remove(&node.position) {
                continue;
            }
            grids.insert(node.id, Grid::default());
            stack.push(node.position);
            while let Some(cell) = stack.pop() {
                cables.insert(cell, node.id);
                for next in neighbors(cell) {
                    if unvisited.remove(&next) {
                        stack.push(next);
                    }
                }
            }
        }

        let mut connections = BTreeMap::new();
        let mut loads = BTreeSet::new();
        for (id, node) in ordered {
            let connection = match node.role {
                PowerRole::Cable => Connection::Connected {
                    grid_id: cables[&node.position],
                },
                PowerRole::Load => {
                    loads.insert(id);
                    endpoint(node.position, &cables)
                }
                PowerRole::Generator { available_mj } => {
                    let connection = endpoint(node.position, &cables);
                    if let Connection::Connected { grid_id } = connection {
                        let grid = grids.get_mut(&grid_id).expect("labeled cable has a grid");
                        grid.remaining_mj = grid
                            .remaining_mj
                            .checked_add(available_mj)
                            .ok_or(PowerError::EnergyOverflow)?;
                        if available_mj > 0 {
                            grid.generators.insert(id, available_mj);
                        }
                    }
                    connection
                }
            };
            connections.insert(id, connection);
        }
        Ok(Self {
            connections,
            loads,
            grids,
        })
    }

    /// Includes cables. Unknown IDs return None. Connectivity does not imply supply.
    pub fn connection(&self, id: u64) -> Option<Connection> {
        self.connections.get(&id).copied()
    }

    /// Plan one atomic request. Each load may appear once per request. Even a
    /// zero entry must name a connected load, but draws no energy. Omit idle
    /// devices and skip the request entirely when no devices require power.
    /// The caller orders successive requests and commits only after publication.
    pub fn plan(&mut self, demands: &[Demand]) -> Result<Candidate<'_>, PowerError> {
        if demands.is_empty() {
            return Err(PowerError::EmptyRequest);
        }
        if demands.len() > MAX_EQUIPMENT {
            return Err(PowerError::TooManyDemands);
        }
        let mut ordered = BTreeMap::new();
        for &Demand { load_id, energy_mj } in demands {
            check_id(load_id)?;
            if ordered.insert(load_id, energy_mj).is_some() {
                return Err(PowerError::DuplicateId(load_id));
            }
        }
        let mut by_grid = BTreeMap::<u64, u64>::new();
        let mut total = 0_u64;
        for (id, energy_mj) in ordered {
            let connection = self.connection(id).ok_or(PowerError::UnknownId(id))?;
            if !self.loads.contains(&id) {
                return Err(PowerError::NotLoad(id));
            }
            let grid_id = match connection {
                Connection::Disconnected => return Err(PowerError::Disconnected(id)),
                Connection::Ambiguous => return Err(PowerError::Ambiguous(id)),
                Connection::Connected { grid_id } => grid_id,
            };
            // The checked transaction total bounds every nonnegative subtotal.
            total = total
                .checked_add(energy_mj)
                .ok_or(PowerError::EnergyOverflow)?;
            *by_grid.entry(grid_id).or_default() += energy_mj;
        }

        let mut debits = Vec::new();
        for (grid_id, required_mj) in by_grid {
            let grid = &self.grids[&grid_id];
            if required_mj > grid.remaining_mj {
                return Err(PowerError::InsufficientPower {
                    grid_id,
                    required_mj,
                    available_mj: grid.remaining_mj,
                });
            }
            let mut need = required_mj;
            for (&generator_id, &available) in &grid.generators {
                if need == 0 {
                    break;
                }
                let energy_mj = need.min(available);
                debits.push(Debit {
                    grid_id,
                    generator_id,
                    energy_mj,
                });
                need -= energy_mj;
            }
        }
        debits.sort_unstable_by_key(|d| d.generator_id);
        Ok(Candidate {
            grids: &mut self.grids,
            debits,
        })
    }
}

/// Exclusive borrow keeps the plan current until committed or dropped.
#[must_use = "dropping the candidate leaves the entire budget unchanged"]
#[derive(Debug)]
pub struct Candidate<'a> {
    grids: &'a mut BTreeMap<u64, Grid>,
    debits: Vec<Debit>,
}

impl Candidate<'_> {
    /// Positive draws in ascending generator ID order, one per generator.
    pub fn debits(&self) -> &[Debit] {
        &self.debits
    }

    /// Consume the plan once. No external input or fallible revalidation here.
    pub fn commit(self) {
        for debit in self.debits {
            let grid = self.grids.get_mut(&debit.grid_id).expect("planned grid");
            let remaining = grid
                .generators
                .get_mut(&debit.generator_id)
                .expect("planned supplier");
            *remaining -= debit.energy_mj;
            grid.remaining_mj -= debit.energy_mj;
            if *remaining == 0 {
                grid.generators.remove(&debit.generator_id);
            }
        }
    }
}

#[cfg(test)]
mod tests;
