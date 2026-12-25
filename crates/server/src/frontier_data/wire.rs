//! Private v1 schema. Fixed slot offsets are the slot numbers. Tagged
//! variants have only their required payload. Never persist runtime handles.
use super::*;
use crate::voxel::{
    fleet::ParkedVehicle,
    survivors::{
        patrol::Facts,
        roster::{ResidentRecord, ScoreRecord},
        Identity,
    },
};
use exa_model::{
    community::{Faction, StockFields},
    item::MAX_ITEM_KEY,
    relief::{Character, Claim, Phase, Request},
    vehicle::{AssemblyFields, CARGO_SLOTS},
};
use exa_protocol::{InventoryEntry, ItemInstance};
use rkyv::{rancor::Error, Archive, Deserialize, Serialize};
use std::num::NonZeroU32;

#[derive(Archive, Serialize, Deserialize)]
struct File {
    version: u32,
    generation: String,
    seed: u64,
    world_tick: u64,
    elapsed: u64,
    mode: u8,
    next_id: u64,
    loaded_mj: u128,
    driven_mj: u128,
    discarded_mj: u128,
    vehicles: Vec<Car>,
    residents: Vec<Resident>,
    scores: Vec<Score>,
}

#[derive(Archive, Serialize, Deserialize)]
struct Car {
    id: u64,
    revision: u64,
    position: [f32; 3],
    yaw: f32,
    front_axle: Option<u8>,
    rear_axle: Option<u8>,
    seat: Option<u8>,
    engine: Option<u8>,
    cargo_box: Option<u8>,
    fuel_mj: u64,
    slots: [Option<Stack>; CARGO_SLOTS],
}

#[derive(Archive, Serialize, Deserialize)]
struct Stack {
    id: String,
    quantity: u32,
    tool: Option<Tool>,
}

#[derive(Archive, Serialize, Deserialize)]
struct Tool {
    uuid: [u8; 16],
    durability: u32,
}

#[derive(Archive, Serialize, Deserialize)]
struct Resident {
    home: [i32; 2],
    faction: u8,
    network_id: u32,
    uuid: [u8; 16],
    start: [i32; 3],
    end: [i32; 3],
    position: [f32; 3],
    yaw: f32,
    outbound: bool,
    wait_ticks: u8,
    revision: u64,
    stock_faction: u8,
    planks: u32,
    berries: u32,
    drinks: u32,
    rations: u32,
    bandages: u32,
    scrap: u32,
    created_at: u64,
    tick: u64,
    serial: u64,
    phase: Notice,
}

#[derive(Archive, Serialize, Deserialize)]
enum Notice {
    Waiting {
        ready_at: u64,
    },
    Active {
        opened_at: u64,
        quantity: u32,
        claim: Option<Owner>,
    },
}

#[derive(Archive, Serialize, Deserialize)]
struct Owner {
    uuid: [u8; 16],
    generation: u32,
    accepted_at: u64,
}

#[derive(Archive, Serialize, Deserialize)]
struct Score {
    uuid: [u8; 16],
    generation: u32,
    valley_aid: i8,
    road_crew: i8,
}

impl From<&ParkedVehicle> for Car {
    fn from(v: &ParkedVehicle) -> Self {
        let a = v.assembly;
        Self {
            id: v.id,
            revision: v.revision,
            position: v.position,
            yaw: v.yaw,
            front_axle: a.front_axle,
            rear_axle: a.rear_axle,
            seat: a.seat,
            engine: a.engine,
            cargo_box: a.cargo_box,
            fuel_mj: a.fuel_millijoules,
            slots: v.cargo.each_ref().map(|s| {
                s.as_ref().map(|e| Stack {
                    id: e.item_id.clone(),
                    quantity: e.quantity,
                    tool: e.instance.map(|i| Tool {
                        uuid: i.uuid,
                        durability: i.durability,
                    }),
                })
            }),
        }
    }
}

impl From<Car> for ParkedVehicle {
    fn from(v: Car) -> Self {
        Self {
            id: v.id,
            revision: v.revision,
            position: v.position,
            yaw: v.yaw,
            assembly: AssemblyFields {
                front_axle: v.front_axle,
                rear_axle: v.rear_axle,
                seat: v.seat,
                engine: v.engine,
                cargo_box: v.cargo_box,
                fuel_millijoules: v.fuel_mj,
            },
            cargo: v.slots.map(|s| {
                s.map(|e| InventoryEntry {
                    item_id: e.id,
                    quantity: e.quantity,
                    instance: e.tool.map(|i| ItemInstance {
                        uuid: i.uuid,
                        durability: i.durability,
                    }),
                })
            }),
        }
    }
}

impl From<&ResidentRecord> for Resident {
    fn from(r: &ResidentRecord) -> Self {
        let p = r.patrol;
        let id = p.identity;
        let s = r.stock;
        Self {
            home: id.home,
            faction: id.faction as u8,
            network_id: id.network_id,
            uuid: id.uuid,
            start: p.start,
            end: p.end,
            position: p.position,
            yaw: p.yaw,
            outbound: p.outbound,
            wait_ticks: p.wait_ticks,
            revision: r.revision,
            stock_faction: r.faction_id,
            planks: s.planks,
            berries: s.berries,
            drinks: s.drinks,
            rations: s.rations,
            bandages: s.bandages,
            scrap: s.scrap,
            created_at: r.created_at,
            tick: r.tick,
            serial: r.serial,
            phase: match r.phase {
                Phase::Waiting { ready_at } => Notice::Waiting { ready_at },
                Phase::Active(q) => Notice::Active {
                    opened_at: q.opened_at,
                    quantity: q.quantity.get(),
                    claim: q.claim.map(|c| Owner {
                        uuid: c.owner.uuid(),
                        generation: c.owner.generation(),
                        accepted_at: c.accepted_at,
                    }),
                },
            },
        }
    }
}

impl TryFrom<Resident> for ResidentRecord {
    type Error = anyhow::Error;
    fn try_from(r: Resident) -> Result<Self> {
        let identity = Identity {
            home: r.home,
            faction: Faction::from_id(r.faction).context("invalid resident faction")?,
            network_id: r.network_id,
            uuid: r.uuid,
        };
        let phase = match r.phase {
            Notice::Waiting { ready_at } => Phase::Waiting { ready_at },
            Notice::Active {
                opened_at,
                quantity,
                claim,
            } => Phase::Active(Request {
                opened_at,
                quantity: NonZeroU32::new(quantity).context("zero relief quantity")?,
                claim: claim
                    .map(|c| -> Result<Claim> {
                        Ok(Claim {
                            owner: Character::new(c.uuid, c.generation)
                                .context("invalid claimant")?,
                            accepted_at: c.accepted_at,
                        })
                    })
                    .transpose()?,
            }),
        };
        Ok(Self {
            patrol: Facts {
                identity,
                start: r.start,
                end: r.end,
                position: r.position,
                yaw: r.yaw,
                outbound: r.outbound,
                wait_ticks: r.wait_ticks,
            },
            revision: r.revision,
            faction_id: r.stock_faction,
            stock: StockFields {
                planks: r.planks,
                berries: r.berries,
                drinks: r.drinks,
                rations: r.rations,
                bandages: r.bandages,
                scrap: r.scrap,
            },
            created_at: r.created_at,
            tick: r.tick,
            serial: r.serial,
            phase,
        })
    }
}

fn mode_id(mode: GameMode) -> u8 {
    match mode {
        GameMode::Sandbox => 0,
        GameMode::Survival => 1,
    }
}

impl File {
    fn capture(c: Checkpoint<'_>, d: &Data) -> Self {
        Self {
            version: DATA_VERSION,
            generation: c.generation.to_owned(),
            seed: d.roster.seed,
            world_tick: c.world_tick,
            elapsed: d.roster.as_of,
            mode: mode_id(c.mode),
            next_id: d.fleet.next_id,
            loaded_mj: d.energy.loaded_mj(),
            driven_mj: d.energy.driven_mj(),
            discarded_mj: d.energy.discarded_mj(),
            vehicles: d.fleet.vehicles.iter().map(Car::from).collect(),
            residents: d.roster.residents.iter().map(Resident::from).collect(),
            scores: d
                .roster
                .scores
                .iter()
                .map(|s| Score {
                    uuid: s.uuid,
                    generation: s.generation,
                    valley_aid: s.valley_aid,
                    road_crew: s.road_crew,
                })
                .collect(),
        }
    }

    fn into_data(self) -> Result<Data> {
        Ok(Data {
            energy: Energy::from_archive(self.loaded_mj, self.driven_mj, self.discarded_mj),
            fleet: FleetSnapshot {
                next_id: self.next_id,
                vehicles: self.vehicles.into_iter().map(Into::into).collect(),
            },
            roster: Snapshot {
                seed: self.seed,
                as_of: self.elapsed,
                residents: self
                    .residents
                    .into_iter()
                    .map(ResidentRecord::try_from)
                    .collect::<Result<_>>()?,
                scores: self
                    .scores
                    .into_iter()
                    .map(|s| ScoreRecord {
                        uuid: s.uuid,
                        generation: s.generation,
                        valley_aid: s.valley_aid,
                        road_crew: s.road_crew,
                    })
                    .collect(),
            },
        })
    }
}

// Adler-32 over the exact rkyv bytes catches accidental corruption even
// when a changed fact would still be legal. No authenticity guarantee.
fn checksum(bytes: &[u8]) -> [u8; 4] {
    let (mut a, mut b) = (1u32, 0u32);
    for chunk in bytes.chunks(4096) {
        for &byte in chunk {
            a += u32::from(byte);
            b += a;
        }
        a %= 65521;
        b %= 65521;
    }
    ((b << 16) | a).to_le_bytes()
}

fn serialize(file: &File) -> Result<Vec<u8>> {
    let bytes = rkyv::to_bytes::<Error>(file).context("serialize frontier")?;
    let mut payload = Vec::with_capacity(bytes.len() + 4);
    payload.extend_from_slice(&bytes);
    payload.extend_from_slice(&checksum(&bytes));
    Ok(payload)
}

pub(super) fn encode(c: Checkpoint<'_>, d: &Data) -> Result<Vec<u8>> {
    serialize(&File::capture(c, d))
}

pub(super) fn decode(payload: &[u8], c: Checkpoint<'_>) -> Result<Data> {
    let (bytes, stored) = payload.split_at(
        payload
            .len()
            .checked_sub(4)
            .context("missing frontier checksum")?,
    );
    ensure!(stored == checksum(bytes), "frontier checksum mismatch");
    let root = rkyv::access::<ArchivedFile, Error>(bytes).context("validate frontier rkyv")?;
    ensure!(
        root.version.to_native() == DATA_VERSION,
        "unsupported frontier version"
    );
    ensure!(
        root.generation.as_str() == c.generation
            && root.seed.to_native() == c.seed
            && root.world_tick.to_native() == c.world_tick
            && root.elapsed.to_native() == c.clock.elapsed_ticks()
            && root.mode == mode_id(c.mode),
        "frontier checkpoint mismatch"
    );
    ensure!(
        Counts::checked(root.vehicles.len(), root.residents.len(), root.scores.len())? == c.counts,
        "frontier record count mismatch"
    );
    for v in root.vehicles.iter() {
        for slot in &v.slots {
            if let Some(item) = slot.as_ref() {
                ensure!(item.id.len() <= MAX_ITEM_KEY, "oversized cargo key");
            }
        }
    }
    // All variable lengths (including generation) are bounded before allocating.
    let file = rkyv::deserialize::<File, Error>(root).context("deserialize frontier")?;
    // Reject unreferenced bytes, hidden payloads behind absent tags and gaps.
    ensure!(
        rkyv::to_bytes::<Error>(&file)?.as_slice() == bytes,
        "noncanonical frontier record"
    );
    file.into_data()
}

#[cfg(test)]
mod tests;
