//! Independent single-thread control. See docs/r10/mesh-cpu.md for the
//! whitespace table exported from verified compiler output and A2 boundaries.
use super::*;
use std::{env, fs, time::Instant};

mod r10_input;

fn apply_sample(
    model: &mut Client3d,
    reader: &mut r10_input::Reader,
    mut bytes: &[u8],
) -> anyhow::Result<()> {
    while !bytes.is_empty() {
        let msg = reader.take(&mut bytes)?;
        let session = reader.session;
        match msg {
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
    reader.finish_sample()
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
    let digest = env::var("EXA_R10_V37_SHA256").unwrap();
    let mut reader = r10_input::Reader::open(&bytes, &digest).unwrap();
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
            assert_eq!(ready.mesh.vertex_count(), vertices);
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
fn frame_control_rejects_partial_pages_and_binds_input_digest() -> anyhow::Result<()> {
    use exa_protocol::frontier::{
        frame::FrontierSnapshot,
        ground::{GroundPage, GroundUpdate, PAGE_SIZE},
        notices::Notices,
        world::WorldFrame,
        PublicScene,
    };

    let mut bytes = r10_input::login(1);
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
    let mut snapshot = Snapshot3d {
        survival: None,
        seq: 7,
        body: exa_protocol::Body {
            position: [1., 32., 2.],
            velocity: [0.; 3],
            grounded: true,
        },
        flying: false,
        actors: vec![],
        items: vec![],
        hp: 89,
        inventory: Default::default(),
        log: vec![],
        container: None,
        container_error: String::new(),
    };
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
        let mut reader = r10_input::Reader::open(cut, &r10_input::sha256(cut))?;
        let mut model = Client3d::default();
        assert!(apply_sample(&mut model, &mut reader, cut).is_err());
        assert!(model.ground_items().is_empty());
        assert_eq!(model.last_ack(), 0);
    }
    let digest = r10_input::sha256(&bytes);
    let mut reader = r10_input::Reader::open(&bytes, &digest)?;
    let mut model = Client3d::default();
    apply_sample(&mut model, &mut reader, &bytes)?;
    assert_eq!(model.ground_items(), rows);
    assert_eq!(model.last_ack(), 7);
    assert_eq!(model.online().unwrap().tick(), Some(20));
    assert!(r10_input::Reader::open(&bytes[..ends[1]], &digest).is_err());
    Ok(())
}
