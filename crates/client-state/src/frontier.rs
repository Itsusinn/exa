//! Read-only projection of one recipient's authoritative frame.
//! The caller owns frame ordering and lifetime. Discard the entire candidate
//! on error and never pair these caches with another frame's actors.
//! No terrain knowledge, support, access or global completeness is implied.

use exa_protocol::{
    column_at,
    frontier::{self, PublicScene},
    valid_column,
    vehicle::{VehicleSnapshot, VehicleTarget},
    Actor3d, GameMode, NearColumns, Snapshot3d, CHUNK_EDGE, VIEW_RADIUS, WORLD_HEIGHT,
};
use exa_simulation::{
    equipment::CollisionBox,
    targeting::resident::actor_bounds,
    vehicle::{
        drive::DriveState,
        pedestrian::{FrontierObstacles, VehicleObstacles},
        VehiclePose, OCCUPANCY_MARGIN,
    },
};
use std::collections::BTreeMap;

pub mod dialogue;
pub mod driving;
pub mod preview;
#[cfg(test)]
mod tests;

// VoxelWorld::check_registration and the combined entity_data / roster budget.
// These are concurrent world limits, not saved profiles or local sight limits.
const PLAYERS: usize = 16;
const NPCS: usize = 10_000;
const FIRST_NPC: u32 = 1 << 31;
type Feet = [f32; 3];

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Error {
    Public(frontier::Error),
    Receiver,
    Capacity,
    ActorOrder,
    Actor(u32),
    Sandbox,
    Pose(u64),
    Speed(u64),
    Revision(u64),
    Seat(u32),
    DistantVehicle(u64),
    Occupancy,
    Resident(u32),
}

/// Own the public rows once. Parallel drive states follow the immutable
/// vehicle order. Only seated players need an additional index.
#[derive(Debug)]
pub struct PreparedScene {
    receiver: u32,
    rows: PublicScene,
    states: Vec<DriveState>,
    drivers: BTreeMap<u32, usize>,
    vehicles: VehicleObstacles,
    residents: Vec<Feet>,
    walkers: Vec<Feet>,
    player_count: usize,
}

impl PreparedScene {
    /// Use body.position before replay, even during a life transition.
    /// Actors stay with the caller. Only obstacle positions are retained.
    pub fn new(
        mode: GameMode,
        receiver: u32,
        position: Feet,
        actors: &[Actor3d],
        rows: PublicScene,
    ) -> Result<Self, Error> {
        check_limits(receiver, actors)?;
        let view = rows
            .validate_view(position, actors)
            .map_err(Error::Public)?;
        Self::build(mode, receiver, position, actors, rows, view)
    }

    /// The caller has just run FrontierSnapshot::validate_view on these
    /// rows and actors. Client limits and geometry still need checking.
    pub(crate) fn from_validated_frame(
        mode: GameMode,
        receiver: u32,
        world: &Snapshot3d,
        rows: PublicScene,
        view: NearColumns,
    ) -> Result<Self, Error> {
        check_limits(receiver, &world.actors)?;
        Self::build(
            mode,
            receiver,
            world.body.position,
            &world.actors,
            rows,
            view,
        )
    }

    fn build(
        mode: GameMode,
        receiver: u32,
        position: Feet,
        actors: &[Actor3d],
        rows: PublicScene,
        view: NearColumns,
    ) -> Result<Self, Error> {
        if mode == GameMode::Sandbox
            && (!rows.residents().is_empty() || rows.vehicles().iter().any(|v| v.driver.is_some()))
        {
            return Err(Error::Sandbox);
        }
        let (players, zombies) =
            check_actors(mode, receiver, position, actors, rows.residents().len())?;
        let near = near_bounds(view);
        let mut states = Vec::with_capacity(rows.vehicles().len());
        let mut drivers = BTreeMap::new();
        for (index, row) in rows.vehicles().iter().enumerate() {
            let id = row.target.id;
            let pose = VehiclePose::new(row.anchor, row.yaw).map_err(|_| Error::Pose(id))?;
            let state = DriveState::new(pose, row.speed_mm_s).map_err(|_| Error::Speed(id))?;
            if let Some(driver) = row.driver {
                // Fleet::prepare_replace reserves the final revision for
                // leaving and parks the last drive even after an impact.
                if row.target.revision == VehicleTarget::MAX_REVISION
                    || (row.target.revision == VehicleTarget::MAX_OCCUPIED_REVISION
                        && state.speed_mm_s() != 0)
                {
                    return Err(Error::Revision(id));
                }
                // validate_for checked the assembly, both view angles, unique
                // seats and live driver IDs. Actor3d carries yaw only.
                let player = driver.player_id;
                let i = players
                    .binary_search_by_key(&player, |a| a.id)
                    .map_err(|_| Error::Seat(player))?;
                if players[i].position != pose.driver_feet() || players[i].yaw != driver.yaw {
                    return Err(Error::Seat(player));
                }
                drivers.insert(player, index);
            } else if !near.overlaps(&pose.bounds()) {
                return Err(Error::DistantVehicle(id));
            }
            states.push(state);
        }
        // Includes the driver's full head clearance, even for a stopped car
        // with a broken axle. Keep the sorted snapshot for every walk step.
        let vehicles = VehicleObstacles::new(
            states
                .iter()
                .zip(rows.vehicles())
                .map(|(s, v)| (s.pose, v.driver.is_some())),
        )
        .map_err(|_| Error::Occupancy)?;
        let mut residents = Vec::with_capacity(rows.residents().len());
        for row in rows.residents() {
            // validate_for binds feet to the encoded home and a valid column.
            let area = actor_bounds(row.position);
            let [x, z] = column_at(row.position).map(|c| c * CHUNK_EDGE);
            if area.min[1] < 0.
                || area.max[1] > WORLD_HEIGHT as f32
                || [(0, x), (2, z)].into_iter().any(|(i, start)| {
                    area.min[i] < start as f32 || area.max[i] > (start + CHUNK_EDGE) as f32
                })
            {
                return Err(Error::Resident(row.id));
            }
            residents.push(row.position);
        }

        let mut walkers = Vec::with_capacity(actors.len());
        walkers.extend(
            players
                .iter()
                .filter(|a| a.id != receiver && a.hp > 0 && !drivers.contains_key(&a.id))
                .map(|a| a.position),
        );
        let player_count = walkers.len();
        walkers.extend(zombies.iter().map(|a| a.position));
        Ok(Self {
            receiver,
            rows,
            states,
            drivers,
            vehicles,
            residents,
            walkers,
            player_count,
        })
    }

    pub fn receiver(&self) -> u32 {
        self.receiver
    }

    pub fn rows(&self) -> &PublicScene {
        &self.rows
    }

    /// The original row also provides validated_assembly() for drive steps.
    pub fn vehicle(&self, id: u64) -> Option<(&VehicleSnapshot, DriveState)> {
        let i = self
            .rows
            .vehicles()
            .binary_search_by_key(&id, |v| v.target.id)
            .ok()?;
        Some((&self.rows.vehicles()[i], self.states[i]))
    }

    pub fn driven_by(&self, player: u32) -> Option<(&VehicleSnapshot, DriveState)> {
        let &i = self.drivers.get(&player)?;
        Some((&self.rows.vehicles()[i], self.states[i]))
    }

    /// Reuse with obstacles() and the current Grid in step_player_with_frontier.
    /// Excludes the receiver, all seated drivers and residents.
    pub fn walkers(&self) -> &[Feet] {
        &self.walkers
    }

    /// Walking players and zombies respectively, each in ascending actor ID order.
    pub fn split_walkers(&self) -> (&[Feet], &[Feet]) {
        self.walkers.split_at(self.player_count)
    }

    pub fn obstacles(&self) -> FrontierObstacles<'_> {
        FrontierObstacles {
            vehicles: &self.vehicles,
            residents: &self.residents,
        }
    }

    /// For a vehicle Neighborhood, exclude both boxes by ID before any
    /// spatial filtering. Collect once per target, not once per replay tick.
    /// Include resident feet separately alongside walkers for that API.
    pub fn other_boxes(&self, target: u64) -> impl Iterator<Item = CollisionBox> + '_ {
        self.other_poses(target)
            .flat_map(|(pose, occupied)| pose.occupancy(occupied))
    }

    fn other_poses(&self, target: u64) -> impl Iterator<Item = (VehiclePose, bool)> + '_ {
        self.rows
            .vehicles()
            .iter()
            .zip(&self.states)
            .filter(move |(row, _)| row.target.id != target)
            .map(|(row, state)| (state.pose, row.driver.is_some()))
    }

    // The driver is centred on the chassis. Enlarge the horizontal search
    // by more than a rotated half-diagonal before computing exact boxes.
    // The sorted walking obstacles cannot substitute here: they merge equal
    // boxes even if they belong to different vehicles.
    fn other_boxes_in(
        &self,
        target: u64,
        area: CollisionBox,
    ) -> impl Iterator<Item = CollisionBox> + '_ {
        let min = area.min.map(|v| v - OCCUPANCY_MARGIN);
        let max = area.max.map(|v| v + OCCUPANCY_MARGIN);
        self.other_poses(target)
            .filter(move |(pose, _)| {
                let [x, _, z] = pose.position();
                x >= min[0] && x <= max[0] && z >= min[2] && z <= max[2]
            })
            .flat_map(|(pose, occupied)| pose.occupancy(occupied))
            .filter(move |b| area.overlaps(b))
    }
}

fn check_limits(receiver: u32, actors: &[Actor3d]) -> Result<(), Error> {
    if !(1..FIRST_NPC).contains(&receiver) {
        return Err(Error::Receiver);
    }
    if actors.len() > PLAYERS + NPCS {
        return Err(Error::Capacity);
    }
    Ok(())
}

fn check_actors(
    mode: GameMode,
    receiver: u32,
    position: Feet,
    actors: &[Actor3d],
    residents: usize,
) -> Result<(&[Actor3d], &[Actor3d]), Error> {
    if !actors.is_sorted_by(|a, b| a.id < b.id) {
        return Err(Error::ActorOrder);
    }
    let (players, zombies) = actors.split_at(actors.partition_point(|a| a.id < FIRST_NPC));
    let viewer = players.iter().find(|a| a.id == receiver);
    // An awaiting successor still occupies one registration.
    if players.len() + usize::from(viewer.is_none()) > PLAYERS || zombies.len() + residents > NPCS {
        return Err(Error::Capacity);
    }
    if viewer.map_or(mode == GameMode::Sandbox, |a| a.position != position) {
        return Err(Error::Receiver);
    }
    for a in actors {
        // A fatal player may still be present (e.g. sandbox respawn failed).
        // Only live bodies block. Falling Y is not a terrain validity check.
        let valid = if a.id < FIRST_NPC {
            a.id != 0 && a.kind == 0 && a.max_hp == 100 && (0..=100).contains(&a.hp)
        } else {
            let range = (VIEW_RADIUS * CHUNK_EDGE) as f32;
            a.kind == 1
                && a.max_hp == 30
                && (1..=30).contains(&a.hp)
                && [0, 2]
                    .into_iter()
                    .all(|i| (a.position[i] - position[i]).abs() <= range)
        };
        if !valid
            || !a.position.into_iter().all(f32::is_finite)
            || !valid_column(column_at(a.position))
            || !a.yaw.is_finite()
            || a.yaw.abs() > std::f32::consts::TAU
        {
            return Err(Error::Actor(a.id));
        }
    }
    Ok((players, zombies))
}

// All valid near columns form one clipped rectangle. CollisionBox::overlaps
// requires positive volume on every axis, including at negative seams.
fn near_bounds(view: NearColumns) -> CollisionBox {
    let [x, z] = view.ranges();
    let block = |index: i32| (index * CHUNK_EDGE) as f32;
    CollisionBox {
        min: [block(x.start), 0., block(z.start)],
        max: [block(x.end), WORLD_HEIGHT as f32, block(z.end)],
    }
}
