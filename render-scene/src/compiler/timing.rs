//! Compiler wall intervals only. Job order is collection order, id joins the
//! later handoff order in scene.json. An ignored stage has no resource id.
use super::geometry::Encoding;
use exa_client::distant::ReadyMesh;
use serde::Serialize;
use std::time::Duration;

#[derive(Default, Serialize)]
pub(super) struct FrameCost {
    pub tick: u32,
    pub message_end: usize,
    pub decode_us: u128,
    pub sync_ns: u128,
    pub near_us: u128,
    pub distant_us: u128,
    pub discarded: u64,
    pub tail: Polls,
    pub jobs: Vec<JobCost>,
    pub batches: Vec<BatchCost>,
    pub gate_report_ns: u128,
    pub plan_pack_us: u128,
    pub total_us: u128,
}

#[derive(Default, Serialize)]
pub(super) struct BatchCost {
    pub admit_ns: u128,
    pub publish_ns: u128,
    pub snapshot_ns: u128,
    pub gallery_ns: u128,
}

#[derive(Default, Serialize)]
pub(super) struct Polls {
    pub calls: usize,
    pub take_ns: u128,
    sleeps: usize,
    sleep_ns: u128,
    max_sleep_ns: u128,
}

impl Polls {
    pub fn record_sleep(&mut self, duration: Duration) {
        self.sleeps += 1;
        self.sleep_ns += duration.as_nanos();
        self.max_sleep_ns = self.max_sleep_ns.max(duration.as_nanos());
    }
}

#[derive(Default, Serialize)]
pub(super) struct JobCost {
    pub id: Option<usize>,
    pub outcome: Outcome,
    vertices: usize,
    far: Option<Far>,
    terrain_chunk_ns: Option<u128>,
    delivery_ns: Option<u128>,
    polls: Option<Polls>,
    pub stage_ns: u128,
    pub encoding: Encoding,
}

#[derive(Default, Serialize)]
#[serde(rename_all = "snake_case")]
pub(super) enum Outcome {
    #[default]
    Staged,
    Duplicate,
    Stale,
}

// Keep even the deliveries rejected by Display. They have no manifest key.
#[derive(Serialize)]
struct Far {
    session: u64,
    epoch: u64,
    origin: [i32; 2],
    stride: u8,
    revision: u64,
    mesh_revision: u64,
    effective_stride: u16,
}

impl JobCost {
    pub fn near(call: Duration, vertices: usize) -> Self {
        Self {
            vertices,
            terrain_chunk_ns: Some(call.as_nanos()),
            ..Self::default()
        }
    }

    pub fn far(window: Duration, ready: &ReadyMesh, polls: Polls) -> Self {
        let k = ready.key;
        Self {
            vertices: ready.mesh.vertices.len(),
            far: Some(Far {
                session: k.generation,
                epoch: k.epoch,
                origin: k.tile.origin,
                stride: k.tile.stride,
                revision: k.revision,
                mesh_revision: k.mesh_revision,
                effective_stride: ready.effective_stride,
            }),
            delivery_ns: Some(window.as_nanos()),
            polls: Some(polls),
            ..Self::default()
        }
    }
}

#[test]
fn poll_accounting_preserves_actual_sleep_and_empty_jobs() {
    let mut polls = Polls {
        calls: 3,
        ..Polls::default()
    };
    polls.record_sleep(Duration::from_nanos(900_000));
    polls.record_sleep(Duration::from_nanos(300_000));
    let ready = ReadyMesh {
        key: exa_client::distant::Key {
            generation: 1,
            epoch: 2,
            tile: exa_render_replay::coverage::Tile {
                origin: [-32, 0],
                stride: 2,
            },
            revision: 7,
            mesh_revision: 8,
        },
        effective_stride: 4,
        mesh: Default::default(),
    };
    let mut job = JobCost::far(Duration::from_millis(2), &ready, polls);
    job.outcome = Outcome::Duplicate;
    let data = serde_json::to_value(job).unwrap();
    assert_eq!(data["outcome"], "duplicate");
    assert_eq!(data["far"]["effective_stride"], 4);
    assert_eq!(data["polls"]["sleep_ns"], 1_200_000);
    assert_eq!(data["polls"]["max_sleep_ns"], 900_000);
    assert_eq!(data["polls"]["sleeps"], 2);
    assert_eq!(data["delivery_ns"], 2_000_000);
    assert!(data["terrain_chunk_ns"].is_null());
    assert_eq!(data["vertices"], 0);
    assert!(data["id"].is_null());
}
