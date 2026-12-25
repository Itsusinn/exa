use super::*;
use exa_protocol::{frontier::ground::GroundUpdate, AIR};
use exa_render_replay::{Motion, Pose, Replay};
use serde_json::{json, Value};
mod versions;
mod wire;

fn current_catalog() -> Result<Vec<u8>> {
    Ok(rmp_serde::to_vec(&ServerMessage::ItemCatalog(
        exa_server::items::registry()?.clone(),
    ))?)
}

fn sample_and_messages(catalog: &[u8]) -> Result<(Sample, Vec<u8>)> {
    use ServerMessage::*;
    let mut rx = Receiver::default();
    let mut bytes = vec![];
    let valid_catalog = current_catalog()?;
    let mut feed = |msg: ServerMessage| {
        let encoded = rmp_serde::to_vec(&msg)?;
        bytes.extend_from_slice(&encoded);
        RecordedMessage::body(3, &encoded)?.apply(&mut rx)?;
        if matches!(&msg, ClockSync { .. }) {
            // Build the expected state independently of negative wire mutations.
            bytes.extend_from_slice(catalog);
            RecordedMessage::body(3, &valid_catalog)?.apply(&mut rx)?;
        }
        Ok::<_, anyhow::Error>(())
    };
    feed(Welcome3d {
        seed: CAPTURE_SEED,
        player_id: 1,
        rotation: [0.; 2],
    })?;
    feed(ClockSync {
        mode: GameMode::Sandbox,
        clock: Default::default(),
    })?;
    feed(DistantView {
        center: [0; 2],
        epoch: 2,
    })?;
    for x in -1..=1 {
        for z in -1..=1 {
            for y in 0..8 {
                feed(Chunk3d {
                    origin: [x * 16, y * 16, z * 16],
                    blocks: vec![AIR; 4096],
                })?;
            }
        }
    }
    feed(wire::frame(9, 123, GroundUpdate::Inline))?;
    let sample = Sample {
        name: "unit".into(),
        key: Key {
            tick: 0,
            motion: Motion::Cut,
            pose: Pose {
                eye: [0., 1.58, 0.],
                yaw: 0.,
                pitch: 0.,
                fov_y_deg: 72.,
            },
        },
        require: None,
        edit: None,
        end: bytes.len(),
        elapsed_ms: 2,
        authority_tick: 7,
        explored: rx.model.terrain.columns().into_iter().collect(),
        state: rx.state()?,
    };
    Ok((sample, bytes))
}

fn fixture() -> Result<(Index, Vec<u8>)> {
    let (sample, bytes) = sample_and_messages(&current_catalog()?)?;
    let mut index = Index::new("127.0.0.1:10000".into(), 1)?;
    index.samples.push(sample);
    Ok((index, bytes))
}

fn sha256(bytes: &[u8]) -> String {
    use ring::digest::{digest, SHA256};
    digest(&SHA256, bytes)
        .as_ref()
        .iter()
        .map(|b| format!("{b:02x}"))
        .collect()
}

#[test]
fn collector_and_reader_bind_protocol_binary_and_original_index_bytes() -> Result<()> {
    let (mut index, bytes) = fixture()?;
    let metadata = serde_json::to_vec(&index)?;
    let d = Dataset::from_parts(metadata.clone(), bytes.clone())?;
    let recording = d.replay().recording();
    assert_eq!((recording.version, recording.protocol), (3, 37));
    assert_eq!(recording.protocol, exa_protocol::PROTOCOL_VERSION);
    let producer = &index.producer;
    assert_eq!(producer.protocol, recording.protocol);
    assert_eq!(
        producer.collector_sha256,
        sha256(&std::fs::read(std::env::current_exe()?)?)
    );
    assert_eq!(&recording.collector_sha256, &producer.collector_sha256);
    let track = serde_json::to_vec_pretty(recording)?;
    let stored = Dataset::decode(&track, metadata.clone(), bytes.clone())?;
    let mut scene = stored.cursor();
    scene.advance(0)?;
    assert_eq!(
        scene.model().item_registry.as_ref(),
        Some(exa_server::items::registry()?)
    );
    for (bad, reason) in [
        (vec![], "missing login catalog"),
        (
            [current_catalog()?, current_catalog()?].concat(),
            "unexpected catalog",
        ),
    ] {
        let (sample, messages) = sample_and_messages(&bad)?;
        let mut index = Index::new("127.0.0.1:10000".into(), 1)?;
        index.samples.push(sample);
        let bad = Dataset::from_parts(serde_json::to_vec(&index)?, messages)?;
        let error = bad.cursor().advance(0).unwrap_err();
        assert!(format!("{error:#}").contains(reason), "{error:#}");
    }

    // This is a different, structurally valid producer. Only the index changed.
    let other = "ab".repeat(32);
    index.producer.collector_sha256 = other.clone();
    let changed = serde_json::to_vec(&index)?;
    assert!(Dataset::from_parts(changed.clone(), bytes.clone()).is_err());
    assert!(Dataset::decode(&track, changed.clone(), bytes.clone()).is_err());
    let mut declared = recording.clone();
    declared.collector_sha256 = other;
    let mismatch = serde_json::to_vec(&declared)?;
    Replay::from_json(&mismatch).map_err(anyhow::Error::msg)?;
    assert!(Dataset::decode(&mismatch, metadata.clone(), bytes.clone()).is_err());
    assert!(Dataset::decode(&mismatch, changed.clone(), bytes.clone()).is_err());
    // A complete offline recording must work on a different reader binary.
    declared.snapshot.id = format!("sha256-{}", sha256(&[changed.as_slice(), &bytes].concat()));
    Dataset::decode(&serde_json::to_vec(&declared)?, changed, bytes.clone())?
        .cursor()
        .advance(0)?;

    let original: Value = serde_json::from_slice(&metadata)?;
    let cases: &[fn(&mut Value)] = &[
        |v| v["version"] = json!(1),
        |v| v["version"] = json!(2),
        |v| v["version"] = json!(4),
        |v| {
            v.as_object_mut().unwrap().remove("producer");
        },
        |v| v["producer"] = Value::Null,
        |v| v["producer"]["protocol"] = json!(35),
        |v| v["producer"]["protocol"] = json!(36),
        |v| v["producer"]["protocol"] = json!(38),
        |v| v["producer"]["collector_sha256"] = json!("short"),
        |v| v["producer"]["commit"] = json!("short"),
        |v| v["layout"] = json!("unknown"),
    ];
    for (i, change) in cases.iter().enumerate() {
        let mut bad = original.clone();
        change(&mut bad);
        let bad = serde_json::to_vec(&bad)?;
        assert!(
            Dataset::from_parts(bad.clone(), bytes.clone()).is_err(),
            "writer {i}"
        );
        let mut rebound = recording.clone();
        rebound.snapshot.id = format!("sha256-{}", sha256(&[bad.as_slice(), &bytes].concat()));
        assert!(
            Dataset::decode(&serde_json::to_vec(&rebound)?, bad, bytes.clone()).is_err(),
            "reader {i}"
        );
    }
    Ok(())
}

#[test]
fn independent_cursors_reconstruct_the_same_near_grid() -> Result<()> {
    let (index, data) = fixture()?;
    let d = Dataset::from_parts(serde_json::to_vec(&index)?, data)?;
    assert_eq!(d.replay().recording().snapshot.sim_tick, 9);
    assert_eq!(d.replay().recording().snapshot.clock_tick, 1);
    assert_eq!(d.index().samples[0].authority_tick, 7);
    let mut a = d.cursor();
    let mut b = d.cursor();
    assert!(a.advance(1).is_err());
    a.advance(0)?;
    assert!(!b.model().ready);
    b.advance(0)?;
    assert!(a.model().ready && a.model().terrain == b.model().terrain);
    assert_eq!(a.model().distant.epoch, 2);
    assert!(!near_ready(a.model()));
    assert!(a.advance(0).is_err());
    assert!(a.advance(1).is_err());
    Ok(())
}

#[test]
fn deltas_preserve_empty_steps_and_reject_split_messages() -> Result<()> {
    let (mut index, bytes) = fixture()?;
    let mut second: Sample = serde_json::from_slice(&serde_json::to_vec(&index.samples[0])?)?;
    second.key.tick = 1;
    second.key.motion = Motion::Fly;
    index.samples.push(second);
    let load = |index: &Index| Dataset::from_parts(serde_json::to_vec(index)?, bytes.clone());
    let data = load(&index)?;
    assert_eq!(data.delta(0)?, bytes);
    assert!(data.delta(1)?.is_empty());
    assert!(data.delta(2).is_err());
    let mut scene = data.cursor();
    scene.advance(0)?;
    scene.advance(1)?;
    index.samples[0].end -= 1;
    assert!(load(&index)?.cursor().advance(0).is_err());
    Ok(())
}

#[test]
fn rejects_wrong_contract_trailing_data_and_bad_deltas() -> Result<()> {
    let (mut index, mut data) = fixture()?;
    let build = |i: &Index, d: &[u8]| Dataset::from_parts(serde_json::to_vec(i)?, d.to_vec());
    build(&index, &data)?.cursor().advance(0)?;
    index.version = 4;
    assert!(build(&index, &data).is_err());
    index.version = 2;
    assert!(build(&index, &data).is_err());
    index.version = 1;
    assert!(build(&index, &data).is_err());
    index.version = 3;
    index.samples[0].end += 1;
    assert!(build(&index, &data).is_err());
    index.samples[0].end -= 1;
    index.samples[0].require = Some(Coverage::Full);
    assert!(build(&index, &data)?.cursor().advance(0).is_err());
    index.samples[0].require = None;
    index.samples[0].edit = Some(Change::Edit {
        voxel: [0; 3],
        before: AIR,
        after: 3,
    });
    assert!(build(&index, &data)?.cursor().advance(0).is_err());
    index.samples[0].edit = None;
    data.push(0xc1);
    assert!(build(&index, &data).is_err());
    index.samples[0].end += 1;
    let d = build(&index, &data)?;
    let mut cursor = d.cursor();
    assert!(cursor.advance(0).is_err());
    assert!(cursor.advance(0).is_err());
    Ok(())
}

#[test]
fn rejects_changed_payload_or_track() -> Result<()> {
    let (index, mut data) = fixture()?;
    let metadata = serde_json::to_vec(&index)?;
    let d = Dataset::from_parts(metadata.clone(), data.clone())?;

    let mut recording = d.replay().recording().clone();
    let track = serde_json::to_vec(&recording)?;
    Dataset::decode(&track, metadata.clone(), data.clone())?
        .cursor()
        .advance(0)?;
    recording.camera[0].pose.yaw += 0.1;
    assert!(Dataset::decode(
        &serde_json::to_vec(&recording)?,
        metadata.clone(),
        data.clone()
    )
    .is_err());
    data[0] ^= 1;
    assert!(Dataset::decode(&track, metadata, data).is_err());
    Ok(())
}
