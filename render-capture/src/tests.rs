use super::*;
use exa_protocol::{Body, Snapshot3d, AIR};
use exa_render_replay::{Motion, Pose};

// Small protocol fixture, never exported or used for performance measurements.
fn fixture() -> Result<(Index, Vec<u8>)> {
    use ServerMessage::*;
    let mut rx = Receiver::default();
    let mut bytes = vec![];
    let mut feed = |msg| {
        rmp_serde::encode::write(&mut bytes, &msg)?;
        rx.apply(msg)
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
    feed(World3d(Snapshot3d {
        survival: None,
        seq: 123,
        body: Body::default(),
        flying: true,
        actors: vec![],
        items: vec![],
        hp: 100,
        inventory: Default::default(),
        log: vec![],
        container: None,
        container_error: String::new(),
    }))?;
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
        state: State::read(&rx.model, 1)?,
    };
    Ok((
        Index {
            version: 1,
            seed: R6_SEED,
            address: "127.0.0.1:10000".into(),
            world_created_ms: 1,
            samples: vec![sample],
        },
        bytes,
    ))
}

#[test]
fn independent_cursors_reconstruct_the_same_near_grid() -> Result<()> {
    let (index, data) = fixture()?;
    let d = Dataset::from_parts(serde_json::to_vec(&index)?, data)?;
    assert_eq!(d.replay().recording().snapshot.sim_tick, 7);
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
    index.version = 2;
    assert!(build(&index, &data).is_err());
    index.version = 1;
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
