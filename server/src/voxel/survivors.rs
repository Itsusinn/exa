//! Read-only planning for the authority's first exploration of a settlement.
//! No inventory rolls, neighboring terrain requests or world writes.
pub mod patrol;
pub mod roster;

use exa_model::community::Faction;
use exa_protocol::{
    column_at, container_block, furniture, valid_column, valid_position, valid_voxel,
    ContainerSnapshot, FurnitureKind, GameMode, AIR, BASALT, CHUNK_EDGE, PINE_WOOD, PLANK,
    WORLD_HEIGHT, WORLD_LIMIT,
};
use exa_simulation::{
    container_reachable, equipment::CollisionBox, grid::Grid, overlaps_grid, HEIGHT, RADIUS,
};

const MAX_ANCHORS: usize = 8;
const SPAWN_RADIUS: f32 = 18.;
type Cell = [i32; 3];
type Position = [f32; 3];

/// The home column stays fixed even if a resident later moves or leaves.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Identity {
    pub home: [i32; 2],
    pub faction: Faction,
    pub network_id: u32,
    pub uuid: [u8; 16],
}

impl Identity {
    pub fn for_home(seed: u64, home: [i32; 2], faction: Faction) -> Option<Self> {
        if !valid_column(home) {
            return None;
        }
        const HALF: i32 = WORLD_LIMIT / CHUNK_EDGE;
        const { assert!(HALF == 2048) };
        let [x, z] = home.map(|v| (v + HALF) as u32);
        // Players use the low half; starters and R4 own 0x80 and 0x81.
        let prefix = match faction {
            Faction::ValleyAid => 0x8200_0000,
            Faction::RoadCrew => 0x8300_0000,
        };
        let network_id = prefix | (x << 12) | z;
        // UUIDv8, variant 10. Byte 8 separates us from generated equipment
        // (0x80) and zombies (0x81). Preserve every seed and network bit.
        let mut uuid = [0; 16];
        let bytes = seed.to_be_bytes();
        uuid[..6].copy_from_slice(&bytes[..6]);
        uuid[6..10].copy_from_slice(&[0x80, b'S', 0x82, b'R']);
        uuid[10..12].copy_from_slice(&bytes[6..]);
        uuid[12..].copy_from_slice(&network_id.to_be_bytes());
        Some(Self {
            home,
            faction,
            network_id,
            uuid,
        })
    }

    /// On restore reject a noncanonical identity or a collision on EITHER
    /// key, including imported players, items and earlier records in this batch.
    pub fn available(self, seed: u64, taken: impl FnOnce(u32, [u8; 16]) -> bool) -> bool {
        Self::for_home(seed, self.home, self.faction) == Some(self)
            && !taken(self.network_id, self.uuid)
    }
}

/// Supply only the final, road-painted sections and new anchors from the same
/// commit_column call. The world container index and geometry-only previews
/// have no such provenance. Discard the plan if those inputs change.
#[derive(Clone, Copy)]
pub struct FirstExploration<'a> {
    pub mode: GameMode,
    pub seed: u64,
    pub column: [i32; 2],
    pub known: &'a Grid,
    pub staged: &'a Grid,
    pub generated: &'a [ContainerSnapshot],
    pub spawn: Option<Position>,
    /// The R4 slot selected for this very column, before publishing either.
    pub zombie: Option<Position>,
}

#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Candidate {
    identity: Identity,
    anchor: Cell,
    // Centre of the long edge, then its opposite and the four corners.
    room: [Cell; 6],
}

impl Candidate {
    pub fn identity(&self) -> Identity {
        self.identity
    }

    pub fn position(&self) -> Position {
        feet(self.room[0])
    }

    pub fn anchor(&self) -> Cell {
        self.anchor
    }

    /// Recheck just before publishing in the same transaction. The caller
    /// supplies local actor and vehicle reservations (including passengers)
    /// and enforces its live entity budget. A veto never rerolls a position.
    pub fn can_commit(
        &self,
        seed: u64,
        known: &Grid,
        taken: impl FnOnce(u32, [u8; 16]) -> bool,
        occupied: impl Fn(CollisionBox) -> bool,
    ) -> bool {
        self.identity.available(seed, taken)
            && unexplored(known, self.identity.home)
            && self.room.iter().all(|&cell| no_device(known, cell))
            && !occupied(self.clearance())
    }

    // Keep the whole bypass clear, including the sweep between cell centres.
    fn clearance(&self) -> CollisionBox {
        let mut area = actor_bounds(self.position());
        for &cell in &self.room[1..] {
            let body = actor_bounds(feet(cell));
            for i in 0..3 {
                area.min[i] = area.min[i].min(body.min[i]);
                area.max[i] = area.max[i].max(body.max[i]);
            }
        }
        area
    }
}

pub fn actor_bounds([x, y, z]: Position) -> CollisionBox {
    CollisionBox {
        min: [x - RADIUS, y, z - RADIUS],
        max: [x + RADIUS, y + HEIGHT, z + RADIUS],
    }
}

fn unexplored(known: &Grid, [x, z]: [i32; 2]) -> bool {
    (0..WORLD_HEIGHT).step_by(CHUNK_EDGE as usize).all(|y| {
        !known
            .blocks
            .contains_key(&[x * CHUNK_EDGE, y, z * CHUNK_EDGE])
    })
}

fn no_device(grid: &Grid, [x, y, z]: Cell) -> bool {
    (y..=y + 1).all(|h| grid.equipment.at_cell([x, h, z]).next().is_none())
}

fn feet([x, y, z]: Cell) -> Position {
    [x as f32 + 0.5, y as f32, z as f32 + 0.5]
}

impl FirstExploration<'_> {
    /// At most one resident per faction per column, in stable faction order.
    /// All invalid, bootstrap, occupied or unsuitable slots are omitted.
    pub fn candidates(&self) -> Vec<Candidate> {
        let Some(spawn) = self.spawn.filter(|&p| valid_position(p)) else {
            return vec![];
        };
        if self.mode != GameMode::Survival
            || !(1..=MAX_ANCHORS).contains(&self.generated.len())
            || !valid_column(self.column)
            || !unexplored(self.known, self.column)
            || self.staged.blocks.len() != (WORLD_HEIGHT / CHUNK_EDGE) as usize
            || !self.staged.has_column(self.column)
            || self
                .zombie
                .is_some_and(|p| !valid_position(p) || column_at(p) != self.column)
        {
            return vec![];
        }
        let mut anchors = Vec::with_capacity(self.generated.len());
        for chest in self.generated {
            let p @ [x, y, z] = chest.position;
            if chest.revision != 0
                || !valid_voxel(p)
                || column_at(feet(p)) != self.column
                || !container_block(self.staged.get(p))
                || !matches!(self.staged.get([x, y - 1, z]), PLANK | PINE_WOOD)
            {
                return vec![];
            }
            anchors.push(p);
        }
        anchors.sort_unstable();
        if anchors.windows(2).any(|pair| pair[0] == pair[1]) {
            return vec![];
        }
        let mut chosen = Vec::new();
        for faction in Faction::ALL {
            let Some(identity) = Identity::for_home(self.seed, self.column, faction) else {
                continue;
            };
            let kind = match faction {
                Faction::ValleyAid => FurnitureKind::MedicalCabinet,
                Faction::RoadCrew => FurnitureKind::Toolbox,
            };
            if let Some(candidate) = anchors.iter().find_map(|&anchor| {
                let (actual, _) = furniture(self.staged.get(anchor))?;
                if actual != kind {
                    return None;
                }
                self.place(identity, anchor, spawn, &chosen)
            }) {
                chosen.push(candidate);
            }
        }
        chosen
    }

    fn place(
        &self,
        identity: Identity,
        anchor: Cell,
        spawn: Position,
        chosen: &[Candidate],
    ) -> Option<Candidate> {
        // Coprime stride visits each cell once. At most 40 probes per
        // relevant anchor outside the storage access ring, four rotations.
        let [ax, y, az] = anchor;
        let start = ((self.seed ^ u64::from(identity.network_id)) % 49) as i32;
        for i in 0..49 {
            let k = (start + i * 17) % 49;
            let (dx, dz) = (k % 7 - 3, k / 7 - 3);
            if dx.abs().max(dz.abs()) < 2 {
                continue;
            }
            let (x, z) = (ax + dx, az + dz);
            let cell = [x, y, z];
            let [px, _, pz] = feet(cell);
            if (px - spawn[0]).hypot(pz - spawn[2]) < SPAWN_RADIUS || !interior(self.staged, cell) {
                continue;
            }
            for (a, b) in [(1, 0), (-1, 0), (0, 1), (0, -1)] {
                let room = [
                    cell,
                    [x + a, y, z + b],
                    [x - b, y, z + a],
                    [x + b, y, z - a],
                    [x + a - b, y, z + b + a],
                    [x + a + b, y, z + b - a],
                ];
                if !room.iter().all(|&p| walkable(self.staged, p)) {
                    continue;
                }
                let candidate = Candidate {
                    identity,
                    anchor,
                    room,
                };
                let area = candidate.clearance();
                if self.zombie.is_some_and(|p| area.overlaps(&actor_bounds(p)))
                    || chosen.iter().any(|other| area.overlaps(&other.clearance()))
                    || !room[1..]
                        .iter()
                        .any(|&p| container_reachable(self.staged, feet(p), anchor))
                {
                    continue;
                }
                return Some(candidate);
            }
        }
        None
    }
}

fn walkable(grid: &Grid, cell @ [x, y, z]: Cell) -> bool {
    matches!(grid.get([x, y - 1, z]), PLANK | PINE_WOOD)
        && grid.get(cell) == AIR
        && grid.get([x, y + 1, z]) == AIR
        && no_device(grid, cell)
        && !overlaps_grid(feet(cell), grid)
}

fn interior(grid: &Grid, [x, y, z]: Cell) -> bool {
    // R3 clinic/warehouse ceiling or castle upper floor. Exclude lintels,
    // unknown margins, storage fronts and open thresholds onto roads.
    (0..4).all(|h| grid.get([x, y + h, z]) == AIR)
        && match grid.get([x, y + 4, z]) {
            BASALT => true,
            AIR => grid.get([x, y + 5, z]) == PLANK,
            _ => false,
        }
        && (-1..=1).all(|a| {
            (-1..=1).all(|b| {
                let block = grid.get([x + a, y, z + b]);
                block != 255
                    && !container_block(block)
                    && (block != AIR
                        || matches!(grid.get([x + a, y - 1, z + b]), PLANK | PINE_WOOD))
            })
        })
}

#[cfg(test)]
mod tests;
#[cfg(test)]
mod town;
