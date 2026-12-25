//! Independent single-thread control. See docs/r10/mesh-cpu.md for the
//! whitespace table exported from verified compiler output and A2 boundaries.
use super::*;
use std::{env, fs, time::Instant};

#[path = "../../../../tests/support/r10_input.rs"]
mod r10_input;

fn apply_sample(
    model: &mut Client3d,
    reader: &mut r10_input::Reader,
    mut bytes: &[u8],
) -> anyhow::Result<()> {
    use r10_input::Record;
    while !bytes.is_empty() {
        match reader.take(&mut bytes)? {
            Record::Common(msg) if reader.online_layout() => {
                let session = reader.session;
                match *msg {
                    ServerMessage::Welcome3d {
                        player_id,
                        rotation,
                        ..
                    } => model
                        .begin_online(session, player_id, rotation)
                        .map_err(|e| anyhow::anyhow!("A2 welcome: {e:?}"))?,
                    message => {
                        let _ = model
                            .receive_online(session, message)
                            .map_err(|e| anyhow::anyhow!("A2 message: {e:?}"))?;
                    }
                }
            }
            Record::Common(msg) => model.apply(*msg),
            Record::BareWorld(snapshot) => model.apply_legacy_snapshot(*snapshot),
            Record::Catalog35 => {}
        }
    }
    reader.finish_sample()
}

#[test]
fn control_replays_r6_login_and_reconnect() -> anyhow::Result<()> {
    let mut model = Client3d::default();
    let mut reader = r10_input::Reader::fixture();
    for id in [1, 2] {
        let mut sample = r10_input::login(id);
        sample.extend_from_slice(r10_input::WORLD35);
        rmp_serde::encode::write(
            &mut sample,
            &ServerMessage::DistantView {
                epoch: 1,
                center: [id as i32, 0],
            },
        )?;
        apply_sample(&mut model, &mut reader, &sample)?;
        assert_eq!(reader.session, u64::from(id));
        assert_eq!(model.player_id, id);
        assert_eq!(
            model.calendar,
            Some((GameMode::Sandbox, Default::default()))
        );
        assert!(model.item_registry.is_none());
        assert_eq!(model.distant.center, [id as i32, 0]);
        assert_eq!(model.body.position, [1., 32., 2.]);
        assert_eq!((model.inventory.revision, model.hp), (9, 89));
    }
    Ok(())
}

#[test]
fn explicit_v36_uses_the_production_registry() -> anyhow::Result<()> {
    let mut bytes = r10_input::login(1);
    bytes.truncate(bytes.len() - r10_input::CATALOG35.len());
    let registry = exa_server::items::registry()?.clone();
    rmp_serde::encode::write(&mut bytes, &ServerMessage::ItemCatalog(registry.clone()))?;
    bytes.extend_from_slice(r10_input::WORLD35);
    let mut model = Client3d::default();
    let digest = r10_input::sha256(&bytes);
    let mut reader = r10_input::Reader::open(&bytes, Some(&digest), None)?;
    apply_sample(&mut model, &mut reader, &bytes)?;
    assert_eq!(model.item_registry.as_ref(), Some(&registry));
    assert_eq!(model.last_ack(), 7);
    assert_eq!(model.body.position, [1., 32., 2.]);
    assert!(model.online().is_none());
    let mut wrong = r10_input::Reader::open(&bytes, None, Some(&digest))?;
    assert!(apply_sample(&mut Client3d::default(), &mut wrong, &bytes).is_err());
    assert!(apply_sample(&mut model, &mut r10_input::Reader::fixture(), &bytes).is_err());
    Ok(())
}

#[test]
#[ignore = "requires trusted A2 messages and matching compiler jobs"]
fn replay_build() {
    let bytes = fs::read(env::var_os("EXA_MESSAGES").unwrap()).unwrap();
    let input = fs::read_to_string(env::var_os("EXA_JOBS").unwrap()).unwrap();
    let mut fields = input.split_whitespace();
    let mut model = Client3d::default();
    let cancellation = AtomicU64::new(0);
    // The caller independently verifies the matching A2 metadata and jobs.
    let digest = |name| env::var_os(name).map(|s| s.into_string().unwrap());
    let v36 = digest("EXA_R10_V36_SHA256");
    let v37 = digest("EXA_R10_V37_SHA256");
    let mut reader = r10_input::Reader::open(&bytes, v36.as_deref(), v37.as_deref()).unwrap();
    let mut start = 0;
    let mut rows = Vec::new();
    for tick in 0usize.. {
        let Some(next) = fields.next() else { break };
        assert_eq!(next.parse::<usize>().unwrap(), tick);
        let mut field = || fields.next().unwrap();
        let end = field().parse::<usize>().unwrap();
        apply_sample(&mut model, &mut reader, &bytes[start..end]).unwrap();
        start = end;
        model.dirty_chunks.clear();
        let count = field().parse::<usize>().unwrap();
        assert_eq!(count, model.distant.dirty.len(), "tick {tick}");
        for _ in 0..count {
            let key = Key {
                generation: field().parse().unwrap(),
                epoch: field().parse().unwrap(),
                tile: DistantTileKey {
                    origin: [field().parse().unwrap(), field().parse().unwrap()],
                    stride: field().parse().unwrap(),
                },
                revision: field().parse().unwrap(),
                mesh_revision: field().parse().unwrap(),
            };
            let effective = field().parse::<u16>().unwrap();
            let vertices = field().parse::<usize>().unwrap();
            assert_eq!(key.epoch, model.distant.epoch);
            assert!(key.current(&model, reader.session));
            assert!(model.distant.dirty.remove(&key.tile));
            let job = Job {
                key,
                serial: 0,
                blocks: model.distant.tiles[&key.tile].blocks.clone(),
            };
            let begin = Instant::now();
            let result = build(&job, &cancellation);
            let ns = begin.elapsed().as_nanos();
            let ready = result.unwrap();
            assert_eq!(ready.key, key);
            assert_eq!(ready.effective_stride, effective);
            assert_eq!(ready.mesh.vertices.len(), vertices);
            rows.push((tick, effective, vertices, ns));
        }
    }
    assert_eq!(start, bytes.len());
    assert!(!rows.is_empty());
    for (order, (tick, effective, vertices, ns)) in rows.into_iter().enumerate() {
        println!("build {tick} {order} {effective} {vertices} {ns}");
    }
}

#[test]
fn frame_control_rejects_partial_pages_and_never_downgrades_to_bare_worlds() -> anyhow::Result<()> {
    use exa_protocol::frontier::{
        frame::FrontierSnapshot,
        ground::{GroundPage, GroundUpdate, PAGE_SIZE},
        notices::Notices,
        world::WorldFrame,
        PublicScene,
    };

    let mut bytes = r10_input::login(1);
    bytes.truncate(bytes.len() - r10_input::CATALOG35.len());
    let catalog = ServerMessage::ItemCatalog(exa_server::items::registry()?.clone());
    rmp_serde::encode::write(&mut bytes, &catalog)?;
    let login_end = bytes.len();
    let rows: Vec<_> = (1..=PAGE_SIZE as u32 + 1)
        .map(|id| GroundItem3d {
            id,
            position: [1., 32., 2.],
            item_id: FIELD_SUPPLIES.into(),
            instance: None,
        })
        .collect();
    let mut ends = Vec::new();
    for offset in [0, PAGE_SIZE] {
        let page = GroundPage::from_slice(1, 20, &rows, offset).unwrap();
        rmp_serde::encode::write(&mut bytes, &ServerMessage::GroundPage(page))?;
        ends.push(bytes.len());
    }
    let mut snapshot: Snapshot3d =
        rmp_serde::from_slice(&r10_input::WORLD35[b"\x81\xa7World3d".len()..])?;
    snapshot.actors.push(Actor3d {
        id: 1,
        kind: 0,
        position: snapshot.body.position,
        yaw: 0.,
        hp: snapshot.hp,
        max_hp: 100,
    });
    let frame = ServerMessage::World3d(Box::new(WorldFrame {
        snapshot,
        frontier: FrontierSnapshot {
            tick: 20,
            clock: WorldClock::default(),
            scene: PublicScene::default(),
            notices: Notices::new(vec![]).unwrap(),
            private: None,
        },
        ground: GroundUpdate::Paged { total: rows.len() },
    }));
    rmp_serde::encode::write(&mut bytes, &frame)?;
    for end in ends.iter().copied().chain([bytes.len() - 1]) {
        let cut = &bytes[..end];
        let mut reader = r10_input::Reader::open(cut, None, Some(&r10_input::sha256(cut)))?;
        let mut model = Client3d::default();
        assert!(apply_sample(&mut model, &mut reader, cut).is_err());
        assert!(model.ground_items().is_empty());
        assert_eq!(model.last_ack(), 0);
    }
    let digest = r10_input::sha256(&bytes);
    let mut reader = r10_input::Reader::open(&bytes, None, Some(&digest))?;
    let mut model = Client3d::default();
    apply_sample(&mut model, &mut reader, &bytes)?;
    assert_eq!(model.ground_items(), rows);
    assert_eq!(model.last_ack(), 7);
    assert_eq!(model.online().unwrap().tick(), Some(20));
    // A v36 reader rejects both the new page tag and a wrapped world by itself.
    let no_pages = [&bytes[..login_end], &bytes[ends[1]..]].concat();
    for invalid in [&bytes, &no_pages] {
        let mut old = r10_input::Reader::open(invalid, Some(&r10_input::sha256(invalid)), None)?;
        assert!(apply_sample(&mut Client3d::default(), &mut old, invalid).is_err());
    }
    Ok(())
}
