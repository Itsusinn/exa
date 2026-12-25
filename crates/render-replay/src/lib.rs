//! Validated camera tracks and ordered world facts.
//! No clock, world mutation, renderer, I/O or readback is owned here.

pub mod coverage;
mod playback;
pub use playback::*;

pub use exa_protocol::{
    distant_plan, GameMode, CHUNK_EDGE, FAR_DISTANCE, FAR_FINE_RADIUS, PROTOCOL_VERSION,
    SECTIONS_PER_COLUMN, TICKS_PER_SECOND, VIEW_RADIUS,
};
use exa_protocol::{valid_block, valid_column, valid_position, valid_voxel};
use serde::{Deserialize, Serialize};
use std::collections::BTreeMap;

pub const R6_COMMIT: &str = "272f2f876c93a743db2b90626e43be11a85e5a2f";
pub const R6_PROTOCOL: u32 = 35;
pub const R6_HZ: u32 = 30;
pub const R6_SEED: u64 = 12345;
pub const R6_STRIDES: [u8; 6] = [1, 2, 4, 8, 16, 32];
/// A recorded wire layout, independent of the current login version.
pub const V2_PROTOCOL: u32 = 36;
pub const V3_PROTOCOL: u32 = 37;

mod decimal {
    use serde::{de::Error, Deserialize, Deserializer, Serializer};

    pub fn serialize<S: Serializer>(n: &u64, s: S) -> Result<S::Ok, S::Error> {
        s.collect_str(n)
    }

    pub fn deserialize<'de, D: Deserializer<'de>>(d: D) -> Result<u64, D::Error> {
        let raw = String::deserialize(d)?;
        let n = raw.parse::<u64>().map_err(D::Error::custom)?;
        if raw != n.to_string() {
            return Err(D::Error::custom(
                "expected canonical unsigned decimal string",
            ));
        }
        Ok(n)
    }
}

// An absent field belongs to the other format. Explicit null is never a string.
fn present_string<'de, D: serde::Deserializer<'de>>(d: D) -> Result<Option<String>, D::Error> {
    String::deserialize(d).map(Some)
}

/// Wire data is deliberately separate from a validated, playable Replay.
#[derive(Clone, Debug, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Recording {
    pub version: u32,
    #[serde(
        default,
        skip_serializing_if = "Option::is_none",
        deserialize_with = "present_string"
    )]
    pub commit: Option<String>,
    #[serde(
        default,
        skip_serializing_if = "Option::is_none",
        deserialize_with = "present_string"
    )]
    pub collector_sha256: Option<String>,
    pub protocol: u32,
    pub hz: u32,
    pub snapshot: Snapshot,
    pub view: View,
    pub camera: Vec<Key>,
    pub events: Vec<Event>,
    pub checkpoints: Vec<Checkpoint>,
}

#[derive(Clone, Debug, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Snapshot {
    pub source: Source,
    pub id: String,
    pub mode: GameMode,
    #[serde(with = "decimal")]
    pub seed: u64,
    #[serde(with = "decimal")]
    pub sim_tick: u64,
    #[serde(with = "decimal")]
    pub clock_tick: u64,
    /// Authoritative streaming column (X/Z), independent of camera motion.
    pub center: [i32; 2],
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum Source {
    Example,
    Capture,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct View {
    pub near_radius: i32,
    pub guard_radius: i32,
    pub far_m: i32,
    pub strides: [u8; 6],
}

pub const R6_VIEW: View = View {
    near_radius: 3,
    guard_radius: 4,
    far_m: 2048,
    strides: R6_STRIDES,
};

fn valid_digest(s: &str) -> bool {
    s.len() == 64
        && s.bytes()
            .all(|b| b.is_ascii_digit() || (b'a'..=b'f').contains(&b))
        && s.bytes().any(|b| b != b'0')
}

fn check_identity(data: &Recording) -> Result<(), String> {
    match data.version {
        1 if data.commit.as_deref() == Some(R6_COMMIT)
            && data.collector_sha256.is_none()
            && data.protocol == R6_PROTOCOL => {}
        2 | 3
            if data.commit.is_none()
                && data.collector_sha256.as_deref().is_some_and(valid_digest)
                && matches!(
                    (data.version, data.protocol),
                    (2, V2_PROTOCOL) | (3, V3_PROTOCOL)
                )
                && data.snapshot.source == Source::Capture
                && data.snapshot.mode == GameMode::Sandbox
                && data.snapshot.seed == R6_SEED
                && data
                    .snapshot
                    .id
                    .strip_prefix("sha256-")
                    .is_some_and(valid_digest) => {}
        _ => {
            return Err(format!(
                "unsupported replay identity v{} (protocol {})",
                data.version, data.protocol
            ))
        }
    }
    if data.hz != R6_HZ || data.view != R6_VIEW {
        return Err("expected 30 Hz and R6 view".into());
    }
    Ok(())
}

// Playback needs compatible geometry and time. It never negotiates a login.
fn check_runtime() -> Result<(), String> {
    if TICKS_PER_SECOND != u64::from(R6_HZ) {
        return Err(format!(
            "replay requires {R6_HZ} Hz, linked runtime uses {TICKS_PER_SECOND} Hz"
        ));
    }
    if CHUNK_EDGE != 16
        || SECTIONS_PER_COLUMN != 8
        || exa_protocol::MAX_LOADED_SECTIONS != 392
        || exa_protocol::WORLD_HEIGHT != 128
        || exa_protocol::WORLD_LIMIT != 32768
        || VIEW_RADIUS != R6_VIEW.near_radius
        || FAR_FINE_RADIUS != R6_VIEW.guard_radius
        || FAR_DISTANCE != R6_VIEW.far_m
    {
        return Err("linked world bounds, chunk layout or view incompatible with replay".into());
    }
    Ok(())
}

#[derive(Clone, Copy, Debug, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Key {
    pub tick: u32,
    /// Incoming segment. A cut holds the previous pose until this exact tick.
    pub motion: Motion,
    pub pose: Pose,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum Motion {
    Cut,
    Fly,
}

#[derive(Clone, Copy, Debug, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Pose {
    pub eye: [f32; 3],
    pub yaw: f32,
    pub pitch: f32,
    pub fov_y_deg: f32,
}

impl Pose {
    fn valid(self) -> bool {
        let [x, y, z] = self.eye;
        // R6 distant.gd also observes the world from above the voxel ceiling.
        valid_position([x, 0., z])
            && (0.0..exa_protocol::WORLD_LIMIT as f32).contains(&y)
            && (0.0..=std::f32::consts::TAU).contains(&self.yaw.abs())
            && (-1.45..=1.45).contains(&self.pitch)
            && (55.0..=100.0).contains(&self.fov_y_deg)
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Event {
    pub tick: u32,
    pub change: Change,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case", deny_unknown_fields)]
pub enum Change {
    Edit {
        voxel: [i32; 3],
        before: u8,
        after: u8,
    },
    Center([i32; 2]),
    /// Invalidate the old session before any edits at this tick.
    Reconnect([i32; 2]),
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Checkpoint {
    pub tick: u32,
    pub require: Coverage,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum Coverage {
    Near,
    Guard,
    Full,
}

#[derive(Debug)]
pub struct Replay(Recording);

impl Replay {
    pub fn from_json(bytes: &[u8]) -> Result<Self, String> {
        Self::new(serde_json::from_slice(bytes).map_err(|e| e.to_string())?)
    }

    pub fn recording(&self) -> &Recording {
        &self.0
    }

    pub fn new(data: Recording) -> Result<Self, String> {
        check_identity(&data)?;
        check_runtime()?;
        let snapshot = &data.snapshot;
        if snapshot.id.trim().is_empty() || !valid_column(snapshot.center) {
            return Err("invalid snapshot id or center".into());
        }
        let Some(last) = data.camera.last() else {
            return Err("missing camera track".into());
        };
        let end = last.tick;
        if snapshot.sim_tick.checked_add(u64::from(end)).is_none()
            || snapshot.clock_tick.checked_add(u64::from(end)).is_none()
        {
            return Err("simulation or calendar tick overflow".into());
        }

        for (i, key) in data.camera.iter().enumerate() {
            if (i == 0 && (key.tick != 0 || key.motion != Motion::Cut))
                || (i > 0 && key.tick <= data.camera[i - 1].tick)
                || !key.pose.valid()
            {
                return Err(format!("invalid camera key {i} (tick {})", key.tick));
            }
        }
        for (i, point) in data.checkpoints.iter().enumerate() {
            if point.tick > end || (i > 0 && point.tick <= data.checkpoints[i - 1].tick) {
                return Err(format!("invalid checkpoint {i} (tick {})", point.tick));
            }
        }

        let mut blocks = BTreeMap::new();
        let mut center = snapshot.center;
        let mut previous = None;
        for (i, event) in data.events.iter().enumerate() {
            let tick = event.tick;
            let bad = |why| format!("invalid event {i} (tick {tick}): {why}");
            if tick > end || previous.is_some_and(|t| t > tick) {
                return Err(bad("out of order or beyond last key"));
            }
            match event.change {
                Change::Edit {
                    voxel,
                    before,
                    after,
                } => {
                    if !valid_voxel(voxel)
                        || !valid_block(before)
                        || !valid_block(after)
                        || before == after
                        || blocks.insert(voxel, after).is_some_and(|v| v != before)
                    {
                        return Err(bad("bad voxel, block id or edit chain"));
                    }
                }
                Change::Center(next) | Change::Reconnect(next) => {
                    if !valid_column(next) || previous == Some(tick) {
                        return Err(bad("center/session must be valid and first at its tick"));
                    }
                    if matches!(event.change, Change::Reconnect(_)) {
                        let key = data.camera.binary_search_by_key(&tick, |k| k.tick);
                        if !key.is_ok_and(|j| data.camera[j].motion == Motion::Cut) {
                            return Err(bad("reconnect needs a camera cut"));
                        }
                    } else if next == center {
                        return Err(bad("redundant center"));
                    }
                    center = next;
                }
            }
            previous = Some(tick);
        }
        Ok(Self(data))
    }
}
