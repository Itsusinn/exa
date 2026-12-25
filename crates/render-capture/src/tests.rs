use super::*;
use exa_protocol::{frontier::ground::GroundUpdate, ItemDefinition, AIR};
use exa_render_replay::{Motion, Pose, Replay, R6_COMMIT, R6_VIEW};
use serde_json::{json, Value};
mod versions;
mod wire;

// 272f2f876c93a743db2b90626e43be11a85e5a2f, server/assets/items/{blocks,
// equipment,supplies,crafting}.json in ItemRegistry's BTreeMap key order.
fn historical_rows() -> Result<Vec<ItemDefinition>> {
    Ok(serde_json::from_str(include_str!("tests/r6-items.json"))?)
}

// Same external tag and compact row representation as R6 ServerMessage.
// Do not construct a current ItemRegistry to manufacture a historical table.
#[derive(Serialize)]
enum Login35 {
    ItemCatalog(Vec<ItemDefinition>),
}

fn historical_catalog() -> Result<Vec<u8>> {
    let rows = historical_rows()?;
    assert_eq!(rows.len(), 58);
    assert!(rows.windows(2).all(|pair| pair[0].id < pair[1].id));
    let bytes = rmp_serde::to_vec(&Login35::ItemCatalog(rows))?;
    assert_eq!(bytes.len(), 3381);
    assert_eq!(
        sha256(&bytes),
        "aab1cfab369809619891df4630ca2eb4851b4396f4320c6b76661f6f86bee8cb"
    );
    Ok(bytes)
}

fn current_catalog() -> Result<Vec<u8>> {
    Ok(rmp_serde::to_vec(&ServerMessage::ItemCatalog(
        exa_server::items::registry()?.clone(),
    ))?)
}

#[test]
fn v35_catalog_is_not_a_live_registry() -> Result<()> {
    let error = rmp_serde::from_slice::<ServerMessage>(&historical_catalog()?).unwrap_err();
    assert!(
        error
            .to_string()
            .contains("missing or invalid vehicle part"),
        "{error}"
    );
    let current = current_catalog()?;
    let restored: ServerMessage = rmp_serde::from_slice(&current)?;
    assert_eq!(rmp_serde::to_vec(&restored)?, current);
    Ok(())
}

// Small protocol fixture, never exported or used for performance measurements.
fn sample_and_messages(version: u32, catalog: &[u8]) -> Result<(Sample, Vec<u8>)> {
    use ServerMessage::*;
    let mut rx = Receiver::default();
    let mut bytes = vec![];
    let valid_catalog = match version {
        1 => historical_catalog()?,
        2 => wire::catalog36()?,
        3 => current_catalog()?,
        _ => anyhow::bail!("unknown fixture version"),
    };
    let mut feed = |msg: ServerMessage| {
        let encoded = rmp_serde::to_vec(&msg)?;
        bytes.extend_from_slice(&encoded);
        RecordedMessage::body(version, &encoded)?.apply(&mut rx)?;
        if matches!(&msg, ClockSync { .. }) {
            // Build the expected state independently of negative wire mutations.
            bytes.extend_from_slice(catalog);
            RecordedMessage::body(version, &valid_catalog)?.apply(&mut rx)?;
        }
        Ok::<_, anyhow::Error>(())
    };
    feed(Welcome3d {
        seed: R6_SEED,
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
    if version == 3 {
        feed(wire::frame(9, 123, GroundUpdate::Inline))?;
    } else {
        let old = wire::old_world(wire::snapshot())?;
        bytes.extend_from_slice(&old);
        RecordedMessage::body(version, &old)?.apply(&mut rx)?;
    }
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
    let (sample, bytes) = sample_and_messages(3, &current_catalog()?)?;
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
fn historical_login_requires_a_fresh_catalog_after_each_welcome() -> Result<()> {
    let welcome = rmp_serde::to_vec(&ServerMessage::Welcome3d {
        seed: R6_SEED,
        player_id: 1,
        rotation: [0.; 2],
    })?;
    let clock = rmp_serde::to_vec(&ServerMessage::ClockSync {
        mode: GameMode::Sandbox,
        clock: Default::default(),
    })?;
    let catalog = historical_catalog()?;
    let mut rx = Receiver::default();
    let apply = |bytes: &[u8], rx: &mut Receiver| RecordedMessage::body(1, bytes)?.apply(rx);
    assert!(apply(&catalog, &mut rx).is_err());
    for session in 1..=2 {
        apply(&welcome, &mut rx)?;
        assert_eq!(rx.session, session);
        assert!(rx.r6_items.is_none());
        assert!(apply(&catalog, &mut rx).is_err());
        apply(&clock, &mut rx)?;
        apply(&catalog, &mut rx)?;
        assert_eq!(rx.r6_items.as_ref().unwrap(), &historical_rows()?);
        assert!(apply(&catalog, &mut rx).is_err());
    }
    Ok(())
}

#[test]
fn legacy_index_preserves_raw_digest_and_cannot_start_a_new_capture() -> Result<()> {
    let (sample, bytes) = sample_and_messages(1, &historical_catalog()?)?;
    let mut index = json!({
        "version": 1, "seed": 12345, "address": "127.0.0.1:10000",
        "world_created_ms": 1, "samples": [&sample]
    });
    let metadata = serde_json::to_vec_pretty(&index)?;
    let id = format!("sha256-{}", sha256(&[metadata.as_slice(), &bytes].concat()));
    let track = json!({
        "version": 1, "commit": R6_COMMIT, "protocol": 35, "hz": 30, "view": R6_VIEW,
        "snapshot": {"source":"capture", "id": id, "mode":"sandbox", "seed":"12345",
            "sim_tick":"7", "clock_tick":"7", "center":[0,0]},
        "camera": [sample.key], "events": [], "checkpoints": []
    });
    let legacy = serde_json::to_vec(&track)?;
    let d = Dataset::decode(&legacy, metadata.clone(), bytes.clone())?;
    assert_eq!(d.replay().recording().snapshot.id, id);
    assert_eq!(serde_json::to_value(d.replay().recording())?, track);
    assert!(d.index().producer.is_none());
    let mut scene = d.cursor();
    scene.advance(0)?;
    assert_eq!(scene.r6_items().unwrap(), historical_rows()?.as_slice());
    assert!(scene.model().item_registry.is_none());
    assert_eq!(d.delta(0)?, bytes);

    // Recompute both end and digest so failures reach the catalog decoder.
    let mut renamed = historical_rows()?;
    renamed[0].name.push('!');
    let mut reordered = historical_rows()?;
    reordered.swap(0, 1);
    let old = historical_catalog()?;
    for (bad, reason) in [
        (current_catalog()?, "wrong R6 catalog"),
        (
            rmp_serde::to_vec(&Login35::ItemCatalog(renamed))?,
            "wrong R6 catalog",
        ),
        (
            rmp_serde::to_vec(&Login35::ItemCatalog(reordered))?,
            "wrong R6 catalog",
        ),
        (old[..old.len() - 1].to_vec(), "wrong R6 catalog"),
        ([old.as_slice(), &old].concat(), "unexpected R6 catalog"),
        (vec![], "missing login catalog"),
    ] {
        let (_, messages) = sample_and_messages(1, &bad)?;
        let mut changed = index.clone();
        changed["samples"][0]["end"] = json!(messages.len());
        let raw = serde_json::to_vec(&changed)?;
        let mut rebound = track.clone();
        rebound["snapshot"]["id"] = json!(format!(
            "sha256-{}",
            sha256(&[raw.as_slice(), &messages].concat())
        ));
        let input = Dataset::decode(&serde_json::to_vec(&rebound)?, raw, messages)?;
        let mut cursor = input.cursor();
        let error = cursor.advance(0).unwrap_err();
        assert!(format!("{error:#}").contains(reason), "{error:#}");
        assert!(cursor.advance(0).is_err());
    }
    // Even a valid v2 track with the exact v1 payload ID must not pair with v1.
    let mut mixed = d.replay().recording().clone();
    mixed.version = 2;
    mixed.protocol = 36;
    mixed.commit = None;
    mixed.collector_sha256 = Some("cd".repeat(32));
    let mixed = serde_json::to_vec(&mixed)?;
    Replay::from_json(&mixed).map_err(anyhow::Error::msg)?;
    assert!(Dataset::decode(&mixed, metadata.clone(), bytes.clone()).is_err());
    assert!(Dataset::from_parts(metadata.clone(), bytes.clone()).is_err());
    assert!(Dataset::decode(&legacy, serde_json::to_vec(&index)?, bytes.clone()).is_err());
    let mut corrupt = bytes.clone();
    corrupt[0] ^= 1;
    assert!(Dataset::decode(&legacy, metadata, corrupt).is_err());
    index["producer"] = Value::Null;
    assert!(serde_json::from_value::<Index>(index).is_err());
    Ok(())
}

#[test]
fn collector_and_reader_bind_protocol_binary_and_original_index_bytes() -> Result<()> {
    let (mut index, bytes) = fixture()?;
    let metadata = serde_json::to_vec(&index)?;
    let d = Dataset::from_parts(metadata.clone(), bytes.clone())?;
    let recording = d.replay().recording();
    assert_eq!((recording.version, recording.protocol), (3, 37));
    assert_eq!(recording.protocol, exa_protocol::PROTOCOL_VERSION);
    assert!(recording.commit.is_none());
    let producer = index.producer.as_ref().unwrap();
    assert_eq!(producer.protocol, recording.protocol);
    assert_eq!(
        producer.collector_sha256,
        sha256(&std::fs::read(std::env::current_exe()?)?)
    );
    assert_eq!(
        recording.collector_sha256.as_ref(),
        Some(&producer.collector_sha256)
    );
    let track = serde_json::to_vec_pretty(recording)?;
    let stored = Dataset::decode(&track, metadata.clone(), bytes.clone())?;
    let mut scene = stored.cursor();
    scene.advance(0)?;
    assert!(scene.r6_items().is_none());
    assert_eq!(
        scene.model().item_registry.as_ref(),
        Some(exa_server::items::registry()?)
    );
    for (bad, reason) in [
        (historical_catalog()?, "missing or invalid vehicle part"),
        (vec![], "missing login catalog"),
        (
            [current_catalog()?, current_catalog()?].concat(),
            "unexpected catalog",
        ),
    ] {
        let (sample, messages) = sample_and_messages(3, &bad)?;
        let mut index = Index::new("127.0.0.1:10000".into(), 1)?;
        index.samples.push(sample);
        let bad = Dataset::from_parts(serde_json::to_vec(&index)?, messages)?;
        let error = bad.cursor().advance(0).unwrap_err();
        assert!(format!("{error:#}").contains(reason), "{error:#}");
    }

    let mut legacy = recording.clone();
    legacy.version = 1;
    legacy.protocol = 35;
    legacy.commit = Some(R6_COMMIT.into());
    legacy.collector_sha256 = None;
    let legacy = serde_json::to_vec(&legacy)?;
    Replay::from_json(&legacy).map_err(anyhow::Error::msg)?;
    assert!(Dataset::decode(&legacy, metadata.clone(), bytes.clone()).is_err());

    // This is a different, structurally valid producer. Only the index changed.
    let other = "ab".repeat(32);
    index.producer.as_mut().unwrap().collector_sha256 = other.clone();
    let changed = serde_json::to_vec(&index)?;
    assert!(Dataset::from_parts(changed.clone(), bytes.clone()).is_err());
    assert!(Dataset::decode(&track, changed.clone(), bytes.clone()).is_err());
    let mut declared = recording.clone();
    declared.collector_sha256 = Some(other);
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
        |v| v["producer"]["collector_sha256"] = json!(R6_COMMIT),
        |v| v["producer"]["commit"] = json!(R6_COMMIT),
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
