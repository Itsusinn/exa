//! Independent single-thread control. See docs/r10/mesh-cpu.md for the
//! whitespace table exported from verified compiler output and A2 boundaries.
use super::*;
use std::{env, fs, time::Instant};

#[path = "../../../tests/support/r10_input.rs"]
mod r10_input;

fn apply_sample(
    model: &mut Client3d,
    reader: &mut r10_input::Reader,
    mut bytes: &[u8],
) -> anyhow::Result<()> {
    use r10_input::Record;
    while !bytes.is_empty() {
        match reader.take(&mut bytes)? {
            Record::Common(msg) => model.apply(*msg),
            Record::World35(snapshot) => model.apply(ServerMessage::World3d(*snapshot)),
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
    let mut model = Client3d::default();
    let mut reader = r10_input::Reader::open(&bytes, Some(&r10_input::sha256(&bytes)))?;
    apply_sample(&mut model, &mut reader, &bytes)?;
    assert_eq!(model.item_registry.as_ref(), Some(&registry));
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
    // New A2 v2 inputs require an explicit, independently verified message digest.
    let digest = env::var_os("EXA_R10_V36_SHA256").map(|s| s.into_string().unwrap());
    let mut reader = r10_input::Reader::open(&bytes, digest.as_deref()).unwrap();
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
