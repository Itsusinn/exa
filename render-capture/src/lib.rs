//! Versioned capture data. Each sample ends on a MessagePack object boundary.
use anyhow::{ensure, Result};
use exa_client_core::voxel::Client3d;
use exa_protocol::{column_at, GameMode, ServerMessage, MAX_LOADED_SECTIONS};
use exa_render_replay::{Change, Coverage, Key, R6_SEED};
use serde::{Deserialize, Serialize};

pub const MAX_BYTES: usize = 128 << 20;
pub const MAX_SAMPLES: usize = 512;

/// Shared A2/live starting facts. No pre-generated replay geometry.
pub fn target_world() -> Result<exa_server::voxel::VoxelWorld> {
    use exa_protocol::{AIR, PLANK, STONE};
    let mut world = exa_server::voxel::VoxelWorld::new(R6_SEED)?;
    ensure!(world.mode() == GameMode::Sandbox && world.clock().elapsed_ticks() == 0);
    for x in [15, 16] {
        for (y, b) in [(107, STONE), (108, PLANK)] {
            ensure!(world.terrain.get([x, y, 8]) == AIR);
            world.terrain.set([x, y, 8], b);
        }
    }
    Ok(world)
}

#[derive(Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Producer {
    pub protocol: u32,
    pub collector_sha256: String,
}

// Only v1 omits the field. A null value cannot stand in for an absent field.
fn present_producer<'de, D: serde::Deserializer<'de>>(
    d: D,
) -> std::result::Result<Option<Producer>, D::Error> {
    Producer::deserialize(d).map(Some)
}

#[derive(Debug, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Index {
    pub version: u32,
    #[serde(
        default,
        skip_serializing_if = "Option::is_none",
        deserialize_with = "present_producer"
    )]
    pub producer: Option<Producer>,
    pub seed: u64,
    pub address: String,
    pub world_created_ms: u64,
    pub samples: Vec<Sample>,
}

#[derive(Debug, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Sample {
    pub name: String,
    pub key: Key,
    pub require: Option<Coverage>,
    pub edit: Option<Change>,
    pub end: usize,
    pub elapsed_ms: u64,
    pub authority_tick: u64,
    pub explored: Vec<[i32; 2]>,
    pub state: State,
}

#[derive(Debug, Serialize, Deserialize, PartialEq)]
#[serde(deny_unknown_fields)]
pub struct State {
    pub session: u64,
    pub epoch: u64,
    pub center: [i32; 2],
    pub feet: [f32; 3],
    pub clock_sync: u64,
    pub terrain_revision: u64,
    pub equipment_revision: u64,
    pub near: usize,
    pub roots: usize,
    pub targets: usize,
    pub received: usize,
    pub raw_bytes: usize,
}

pub fn near_ready(m: &Client3d) -> bool {
    let [x, z] = m.distant.center;
    m.ready
        && m.distant.epoch > 0
        && column_at(m.body.position) == [x, z]
        && m.terrain.blocks.len() == MAX_LOADED_SECTIONS
        && (-3..=3).all(|dx| (-3..=3).all(|dz| m.terrain.has_column([x + dx, z + dz])))
}
impl State {
    pub fn read(m: &Client3d, session: u64) -> Result<Self> {
        let d = &m.distant;
        let Some((GameMode::Sandbox, clock)) = m.calendar else {
            anyhow::bail!("missing sandbox clock")
        };
        ensure!(
            m.ready && d.epoch > 0 && d.center == column_at(m.body.position),
            "unexpected center"
        );
        Ok(Self {
            session,
            epoch: d.epoch,
            center: d.center,
            feet: m.body.position,
            clock_sync: clock.elapsed_ticks(),
            terrain_revision: m.revision,
            equipment_revision: m.equipment_revision,
            near: m.terrain.blocks.len(),
            roots: d.roots.iter().filter(|k| d.tiles.contains_key(k)).count(),
            targets: d.desired.len(),
            received: d.desired.iter().filter(|k| d.tiles.contains_key(k)).count(),
            raw_bytes: d.raw_bytes(),
        })
    }
    pub fn check(&self, m: &Client3d, require: Option<Coverage>) -> Result<()> {
        if require.is_some() {
            ensure!(near_ready(m), "incomplete near grid");
        }
        if require == Some(Coverage::Full) {
            ensure!(
                self.roots == 81 && self.received == self.targets && self.targets >= 81,
                "incomplete horizon"
            );
        }
        ensure!(require != Some(Coverage::Guard), "unsupported gate");
        Ok(())
    }
}

#[derive(Default)]
pub struct Receiver {
    pub model: Client3d,
    pub session: u64,
    pub ack: u32,
    r6_items: Option<Vec<exa_protocol::ItemDefinition>>,
}
impl Receiver {
    pub fn apply(&mut self, msg: ServerMessage) -> Result<()> {
        use ServerMessage::*;
        match &msg {
            Welcome3d {
                seed, player_id, ..
            } => {
                ensure!(*seed == R6_SEED && *player_id != 0);
                self.session += 1;
                self.ack = 0;
            }
            World3d(s) => {
                ensure!(
                    s.seq >= self.ack
                        && s.survival.is_none()
                        && exa_protocol::valid_position(s.body.position)
                );
                self.ack = s.seq;
            }
            ClockSync {
                mode: GameMode::Sandbox,
                ..
            }
            | EquipmentState { .. }
            | ItemCatalog(_) => {}
            DistantView { center, epoch } => {
                ensure!(*epoch > self.model.distant.epoch && exa_protocol::valid_column(*center))
            }
            DistantTile { key, blocks, .. } => {
                ensure!(exa_protocol::valid_distant_tile(*key, blocks))
            }
            UnloadColumn { column } => ensure!(exa_protocol::valid_column(*column)),
            Chunk3d { origin, blocks } => ensure!(
                exa_protocol::valid_voxel(*origin)
                    && origin.iter().all(|v| v % 16 == 0)
                    && blocks.len() == 4096
                    && blocks.iter().all(|&v| exa_protocol::valid_block(v))
            ),
            _ => anyhow::bail!("unexpected message: {:?}", std::mem::discriminant(&msg)),
        }
        ensure!(self.session > 0 && self.session <= 2);
        self.model.apply(msg);
        ensure!(self.model.terrain.blocks.len() <= MAX_LOADED_SECTIONS);
        Ok(())
    }
}
mod dataset;
mod recorded;
pub use recorded::RecordedMessage;
pub mod gallery;
pub use dataset::{Dataset, Scene};
#[cfg(test)]
mod tests;
