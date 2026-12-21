//! One settled simulation step for one recipient. Only this envelope bounds
//! Snapshot3d.items. Historical captures keep the original Snapshot3d codec.
//!
//! Both peers must establish the session, recipient, mode, catalog and order,
//! check any pages (including cross-page uniqueness and completeness), then
//! call FrontierSnapshot::validate_for with this snapshot and
//! GroundUpdate::validate_for with this tick, items, complete staged state
//! and previous adopted state. Verify removals against actual rows. Keep
//! geometry, access, life and input checks in the world and session. Publish
//! or adopt the whole candidate only after all checks, discard it on error.

use super::{
    frame::FrontierSnapshot,
    ground::{inline, GroundUpdate},
};
use crate::{
    Actor3d, Body, ContainerSnapshot, GroundItem3d, LogEntry, PlayerInventory, Snapshot3d,
    SurvivalSnapshot,
};
use serde::{
    de::{value::SeqAccessDeserializer, Error as _, SeqAccess, Visitor},
    ser::Error as _,
    Deserialize, Deserializer, Serialize, Serializer,
};

#[cfg(test)]
mod tests;

#[derive(Clone, Debug, PartialEq)]
pub struct WorldFrame {
    pub snapshot: Snapshot3d,
    pub frontier: FrontierSnapshot,
    pub ground: GroundUpdate,
}

impl WorldFrame {
    // Nested codecs enforce their own row, time and update bounds. Only
    // check relationships here that need no trusted recipient or history.
    fn check_wire(&self) -> Result<(), &'static str> {
        let tick = self.frontier.tick;
        if tick == 0 || self.frontier.clock.elapsed_ticks() > tick {
            return Err("invalid world simulation tick or calendar");
        }
        if !matches!(self.ground, GroundUpdate::Inline) && !self.snapshot.items.is_empty() {
            return Err("non-inline world carries ground rows");
        }
        if matches!(self.ground, GroundUpdate::Delta { base_tick, .. } if base_tick != tick - 1) {
            return Err("ground delta does not follow its base tick");
        }
        Ok(())
    }
}

// Keep the existing field order and types. Remote derive borrows the actual
// snapshot on write and constructs it directly on read.
#[derive(Serialize, Deserialize)]
#[serde(remote = "Snapshot3d")]
struct SnapshotWire {
    survival: Option<Box<SurvivalSnapshot>>,
    seq: u32,
    body: Body,
    flying: bool,
    actors: Vec<Actor3d>,
    #[serde(with = "inline")]
    items: Vec<GroundItem3d>,
    hp: i32,
    inventory: PlayerInventory,
    log: Vec<LogEntry>,
    container: Option<Box<ContainerSnapshot>>,
    container_error: String,
}

impl Serialize for WorldFrame {
    fn serialize<S: Serializer>(&self, serializer: S) -> Result<S::Ok, S::Error> {
        #[derive(Serialize)]
        struct Parts<'a>(
            #[serde(with = "SnapshotWire")] &'a Snapshot3d,
            &'a FrontierSnapshot,
            &'a GroundUpdate,
        );

        self.check_wire().map_err(S::Error::custom)?;
        Parts(&self.snapshot, &self.frontier, &self.ground).serialize(serializer)
    }
}

// Require an array even for the remote struct. A map could silently omit
// Option fields that must occupy explicit slots in the compact snapshot.
fn snapshot_array<'de, D: Deserializer<'de>>(d: D) -> Result<Snapshot3d, D::Error> {
    struct Array;
    impl<'de> Visitor<'de> for Array {
        type Value = Snapshot3d;

        fn expecting(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
            f.write_str("a compact Snapshot3d array")
        }

        fn visit_seq<A: SeqAccess<'de>>(self, seq: A) -> Result<Snapshot3d, A::Error> {
            SnapshotWire::deserialize(SeqAccessDeserializer::new(seq))
        }
    }
    d.deserialize_seq(Array)
}

impl<'de> Deserialize<'de> for WorldFrame {
    fn deserialize<D: Deserializer<'de>>(deserializer: D) -> Result<Self, D::Error> {
        #[derive(Deserialize)]
        struct Parts(
            #[serde(deserialize_with = "snapshot_array")] Snapshot3d,
            FrontierSnapshot,
            GroundUpdate,
        );

        let Parts(snapshot, frontier, ground) = Parts::deserialize(deserializer)?;
        let frame = Self {
            snapshot,
            frontier,
            ground,
        };
        frame.check_wire().map_err(D::Error::custom)?;
        Ok(frame)
    }
}
