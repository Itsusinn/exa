use exa_render_replay::*;
use serde_json::{json, Value};

const EXAMPLE: &[u8] = include_bytes!("../examples/r6.json");

fn recording() -> Recording {
    serde_json::from_slice(EXAMPLE).unwrap()
}

fn invalid(change: impl FnOnce(&mut Recording)) {
    let mut data = recording();
    Replay::new(data.clone()).expect("the unchanged positive control must be playable");
    change(&mut data);
    assert!(Replay::new(data).is_err());
}

#[test]
fn r6_view_matches_production_plan_at_negative_columns() {
    assert_eq!((R6_PROTOCOL, TICKS_PER_SECOND), (35, 30));
    assert_eq!(
        (exa_protocol::WORLD_HEIGHT, exa_protocol::WORLD_LIMIT),
        (128, 32768)
    );
    assert_eq!((CHUNK_EDGE, SECTIONS_PER_COLUMN), (16, 8));
    assert_eq!((VIEW_RADIUS, FAR_FINE_RADIUS, FAR_DISTANCE), (3, 4, 2048));
    let replay = Replay::from_json(EXAMPLE).unwrap();
    let data = replay.recording();
    assert_eq!((data.version, data.protocol, data.hz), (1, 35, 30));
    assert_ne!(data.protocol, PROTOCOL_VERSION);
    assert_eq!(data.commit.as_deref(), Some(R6_COMMIT));
    assert!(data.collector_sha256.is_none());
    assert_eq!(data.view, R6_VIEW);
    assert_eq!(data.snapshot.seed, R6_SEED);
    assert_eq!(data.snapshot.source, Source::Example);
    assert_eq!(data.snapshot.mode, GameMode::Sandbox);
    let center = exa_protocol::column_at(replay.sample(0).unwrap().eye);
    assert_eq!(center, data.snapshot.center);
    let plan = distant_plan(center);
    assert_eq!(plan.roots.len(), 81);
    for stride in data.view.strides {
        assert!(plan.nodes.iter().any(|node| node.stride == stride));
    }
    assert_eq!(exa_protocol::MAX_LOADED_SECTIONS, 392);
}

#[test]
fn exact_decimal_strings_survive_round_trip() {
    let mut data = recording();
    data.snapshot.seed = u64::MAX;
    data.snapshot.sim_tick = u64::MAX - 120;
    data.snapshot.clock_tick = (1 << 53) + 1;
    let bytes = serde_json::to_vec(&data).unwrap();
    let replay = Replay::from_json(&bytes).unwrap();
    let snapshot = &replay.recording().snapshot;
    assert_eq!(snapshot.seed, u64::MAX);
    assert_eq!(snapshot.sim_tick, data.snapshot.sim_tick);
    assert_eq!(snapshot.clock_tick, data.snapshot.clock_tick);
    for value in [
        json!(12345),
        json!("+1"),
        json!("01"),
        json!("-1"),
        json!("18446744073709551616"),
    ] {
        let mut raw: Value = serde_json::from_slice(EXAMPLE).unwrap();
        raw["snapshot"]["seed"] = value;
        assert!(Replay::from_json(&serde_json::to_vec(&raw).unwrap()).is_err());
    }
    invalid(|d| d.snapshot.sim_tick = u64::MAX - 119);
    invalid(|d| d.snapshot.clock_tick = u64::MAX);
}

#[test]
fn incompatible_or_ambiguous_data_is_rejected() {
    invalid(|d| d.version = 2);
    invalid(|d| d.version = 3);
    invalid(|d| d.commit = None);
    invalid(|d| d.commit = Some(String::new()));
    invalid(|d| d.commit = Some("a".repeat(40)));
    invalid(|d| d.collector_sha256 = Some("a".repeat(64)));
    invalid(|d| d.protocol -= 1);
    invalid(|d| d.protocol += 1);
    invalid(|d| d.protocol = 37);
    invalid(|d| d.hz = 60);
    invalid(|d| d.view.near_radius = 4);
    invalid(|d| d.view.far_m = 1024);
    invalid(|d| d.view.guard_radius = 3);
    invalid(|d| d.view.strides[5] = 64);
    invalid(|d| d.snapshot.id = "  ".into());
    invalid(|d| d.snapshot.center = [-2049, 0]);
    let raw = std::str::from_utf8(EXAMPLE).unwrap();
    for (from, to) in [
        (
            "\"version\": 1",
            "\"version\": 1, \"collector_sha256\": null",
        ),
        ("\"pitch\": 0,", "\"pitch\": 1e500,"),
        ("\"pitch\": 0,", "\"pitch\": 0, \"roll\": 0,"),
        ("\"pitch\": 0,", "\"pitch\": 0, \"pitch\": 1,"),
        ("\"cut\"", "\"linear\""),
        ("\"tick\": 0", "\"tick\": -1"),
        ("\"before\": 0", "\"before\": 255"),
    ] {
        let mutated = raw.replacen(from, to, 1);
        assert_ne!(mutated, raw);
        assert!(Replay::from_json(mutated.as_bytes()).is_err(), "{to}");
    }
}

#[test]
fn v2_is_a_distinct_capture_identity() {
    let mut data = recording();
    data.version = 2;
    data.protocol = 36;
    data.commit = None;
    data.collector_sha256 = Some("ab".repeat(32));
    data.snapshot.source = Source::Capture;
    data.snapshot.id = format!("sha256-{}", "cd".repeat(32));
    let bytes = serde_json::to_vec(&data).unwrap();
    let replay = Replay::from_json(&bytes).unwrap();
    assert_eq!(replay.recording().protocol, 36);
    assert_eq!(replay.sample(0), Some(data.camera[0].pose));
    let cases: &[fn(&mut Recording)] = &[
        |d| d.version = 1,
        |d| d.protocol = 35,
        |d| d.protocol = 37,
        |d| d.commit = Some(R6_COMMIT.into()),
        |d| d.collector_sha256 = None,
        |d| d.collector_sha256 = Some(R6_COMMIT.into()),
        |d| d.collector_sha256 = Some("A".repeat(64)),
        |d| d.collector_sha256 = Some("0".repeat(64)),
        |d| d.collector_sha256 = Some("x".repeat(64)),
        |d| d.snapshot.source = Source::Example,
        |d| d.snapshot.id = "sha256-short".into(),
        |d| d.snapshot.seed += 1,
        |d| d.snapshot.mode = GameMode::Survival,
        |d| d.hz = 31,
        |d| d.view.strides[0] = 2,
        |d| d.camera[0].pose.eye[0] = 32768.,
    ];
    for (i, change) in cases.iter().enumerate() {
        let mut bad = data.clone();
        change(&mut bad);
        assert!(Replay::new(bad).is_err(), "case {i}");
    }
    let mut raw: Value = serde_json::from_slice(&bytes).unwrap();
    assert!(raw.get("commit").is_none());
    raw["commit"] = Value::Null;
    assert!(Replay::from_json(&serde_json::to_vec(&raw).unwrap()).is_err());
}

#[test]
fn v3_requires_protocol_37_and_a_real_capture_identity() {
    let mut data = recording();
    data.version = 3;
    data.protocol = 37;
    data.commit = None;
    data.collector_sha256 = Some("01".repeat(32));
    data.snapshot.source = Source::Capture;
    data.snapshot.id = format!("sha256-{}", "cd".repeat(32));
    let replay = Replay::from_json(&serde_json::to_vec(&data).unwrap()).unwrap();
    assert_eq!(replay.recording().protocol, 37);
    assert_eq!(replay.sample(0), Some(data.camera[0].pose));
    let cases: &[fn(&mut Recording)] = &[
        |d| d.version = 1,
        |d| d.version = 2,
        |d| d.version = 4,
        |d| d.protocol = 35,
        |d| d.protocol = 36,
        |d| d.protocol = 38,
        |d| d.commit = Some(R6_COMMIT.into()),
        |d| d.collector_sha256 = None,
        |d| d.collector_sha256 = Some("0".repeat(64)),
        |d| d.collector_sha256 = Some("A".repeat(64)),
        |d| d.snapshot.source = Source::Example,
        |d| d.snapshot.id = "sha256-bad".into(),
        |d| d.snapshot.seed += 1,
        |d| d.snapshot.mode = GameMode::Survival,
        |d| d.hz = 31,
        |d| d.view.near_radius += 1,
        |d| d.view.strides[0] = 2,
    ];
    for (i, change) in cases.iter().enumerate() {
        let mut bad = data.clone();
        change(&mut bad);
        assert!(Replay::new(bad).is_err(), "case {i}");
    }
}

#[test]
fn validate_camera_and_checkpoint_bounds() {
    invalid(|d| d.camera.clear());
    invalid(|d| d.camera[0].motion = Motion::Fly);
    invalid(|d| d.camera[0].tick = 1);
    invalid(|d| d.camera[1].tick = 61);
    invalid(|d| d.camera.swap(1, 2));
    invalid(|d| d.camera[0].pose.eye[0] = 32768.);
    invalid(|d| d.camera[0].pose.eye[1] = -0.01);
    invalid(|d| d.camera[0].pose.eye[1] = 32768.);
    invalid(|d| d.camera[0].pose.eye[2] = f32::NEG_INFINITY);
    invalid(|d| d.camera[1].pose.yaw = f32::NAN);
    invalid(|d| d.camera[1].pose.pitch = 1.46);
    invalid(|d| d.camera[1].pose.fov_y_deg = 54.);
    invalid(|d| d.camera[1].pose.fov_y_deg = f32::INFINITY);
    invalid(|d| d.checkpoints[0].tick = 61);
    invalid(|d| d.checkpoints[3].tick = 121);
}

#[test]
fn aerial_camera_above_the_world_does_not_extend_voxel_bounds() {
    let mut data = recording();
    let aerial = [-191.5, 53. + 110., 0.5];
    data.camera[0].pose.eye = aerial;
    let replay = Replay::new(data).unwrap();
    assert_eq!(replay.sample(0).unwrap().eye, aerial);
    invalid(|d| {
        d.events[2].change = Change::Edit {
            voxel: [-192, 128, 0],
            before: 0,
            after: 3,
        }
    });
}

#[test]
fn validate_world_order_and_session_boundaries() {
    invalid(|d| d.events.swap(1, 2));
    invalid(|d| d.events[6].tick = 121);
    invalid(|d| d.events[6].tick = 90); // fly, not a cut
    invalid(|d| d.events[1].change = Change::Center([2048, 0]));
    invalid(|d| d.events[1].change = Change::Center([-15, -6]));
    invalid(|d| d.events[3].change = Change::Center([0, 0]));
    invalid(|d| {
        d.events[4].change = Change::Edit {
            voxel: [-240, 32, -84],
            before: 3,
            after: 0,
        }
    });
    invalid(|d| {
        d.events[2].change = Change::Edit {
            voxel: [0, -1, 0],
            before: 0,
            after: 1,
        }
    });
    invalid(|d| {
        d.events[2].change = Change::Edit {
            voxel: [0, 0, 0],
            before: 1,
            after: 1,
        }
    });
}

#[test]
fn repeatable_sampling_cuts_and_shortest_arc() {
    let replay = Replay::from_json(EXAMPLE).unwrap();
    let mid = replay.sample(30).unwrap();
    assert_eq!(mid, replay.sample(30).unwrap());
    assert!((mid.eye[1] - 41.58).abs() < 1e-5);
    assert_eq!(mid.fov_y_deg, 76.);
    assert_eq!(mid.pitch, -0.3);
    assert_eq!(replay.sample(60).unwrap().eye[0], -370.5);
    assert_eq!(replay.sample(61).unwrap().eye[0], -239.5);
    assert_eq!(replay.sample(119), replay.sample(90));
    assert_eq!(replay.sample(120), replay.sample(61));
    assert_eq!(replay.sample(121), None);
    let mut data = recording();
    data.camera[0].pose.yaw = 3.;
    data.camera[1].pose.yaw = -3.;
    let yaw = Replay::new(data).unwrap().sample(30).unwrap().yaw;
    assert!((yaw.abs() - std::f32::consts::PI).abs() < 1e-6);
}

#[test]
fn half_turn_always_takes_negative_yaw_and_preserves_the_endpoint() {
    use std::f32::consts::{FRAC_PI_2, PI};
    for end in [PI, -PI] {
        let mut data = recording();
        data.camera[0].pose.yaw = 0.;
        data.camera[1].pose.yaw = end;
        let replay = Replay::new(data).unwrap();
        assert_eq!(replay.sample(30).unwrap().yaw, -FRAC_PI_2);
        assert_eq!(replay.sample(60).unwrap().yaw, end);
    }
}

#[test]
fn two_consumers_receive_identical_ticks_despite_waiting_and_resampling() {
    let replay = Replay::from_json(EXAMPLE).unwrap();
    let (mut a, mut b) = (replay.playback(), replay.playback());
    let mut edits = Vec::new();
    let mut last_gate = None;
    for tick in 0..=120 {
        let Step::Frame(frame) = a.step() else {
            panic!("missing tick {tick}")
        };
        assert_eq!(
            (frame.tick, frame.sim_tick, frame.clock_tick),
            (tick, u64::from(tick), u64::from(tick))
        );
        assert_eq!(frame.cut, matches!(tick, 0 | 61 | 120));
        assert_eq!(Some(frame.pose), replay.sample(tick));
        let stream = frame.stream;
        match tick {
            0..=60 => assert_eq!(
                (stream.session, stream.epoch, stream.center),
                (1, 1, [-24, 12])
            ),
            61..=64 => assert_eq!(
                (stream.session, stream.epoch, stream.center),
                (1, 2, [-15, -6])
            ),
            65..=119 => assert_eq!(
                (stream.session, stream.epoch, stream.center),
                (1, 3, [-16, -6])
            ),
            _ => assert_eq!(
                (stream.session, stream.epoch, stream.center),
                (2, 1, [-15, -6])
            ),
        }
        for event in frame.events {
            if let Change::Edit {
                voxel,
                before,
                after,
            } = event.change
            {
                edits.push((tick, voxel[0].div_euclid(CHUNK_EDGE), before, after));
            }
        }
        assert_eq!(frame.gate.is_some(), matches!(tick, 0 | 61 | 75 | 120));
        if let Some(gate) = frame.gate {
            assert_eq!(a.step(), Step::Waiting(gate));
            if let Some(old) = last_gate {
                assert!(!a.confirm(old, Coverage::Full));
            }
            if gate.checkpoint.require > Coverage::Near {
                assert!(!a.confirm(gate, Coverage::Near));
            }
            let mut stale = gate;
            stale.stream.session -= 1;
            assert!(!a.confirm(stale, Coverage::Full));
            assert_eq!(a.step(), Step::Waiting(gate));
            assert!(a.confirm(gate, Coverage::Full));
            assert!(!a.confirm(gate, Coverage::Full));
            last_gate = Some(gate);
        }
        let gate = frame.gate;
        assert_eq!(b.step(), Step::Frame(frame));
        if let Some(gate) = gate {
            assert!(b.confirm(gate, gate.checkpoint.require));
        }
    }
    assert_eq!(
        edits,
        [
            (75, -16, 0, 3),
            (75, -15, 0, 7),
            (76, -15, 7, 0),
            (76, -16, 3, 0)
        ]
    );
    assert_eq!(a.step(), Step::Done);
    assert_eq!(a.step(), Step::Done);
    assert_eq!(b.step(), Step::Done);
}
