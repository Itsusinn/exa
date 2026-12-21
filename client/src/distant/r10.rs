//! Independent single-thread control. See docs/r10/mesh-cpu.md for the
//! whitespace table exported from verified compiler output and A2 boundaries.
use super::*;
use std::{env, fs, io::Cursor, time::Instant};

#[test]
#[ignore = "requires trusted A2 messages and matching compiler jobs"]
fn replay_build() {
    let bytes = fs::read(env::var_os("EXA_MESSAGES").unwrap()).unwrap();
    let input = fs::read_to_string(env::var_os("EXA_JOBS").unwrap()).unwrap();
    let mut fields = input.split_whitespace();
    let mut model = Client3d::default();
    let cancellation = AtomicU64::new(0);
    let mut session = 0;
    let mut start = 0;
    let mut rows = Vec::new();
    for tick in 0usize.. {
        let Some(next) = fields.next() else { break };
        assert_eq!(next.parse::<usize>().unwrap(), tick);
        let mut field = || fields.next().unwrap();
        let end = field().parse::<usize>().unwrap();
        let mut delta = Cursor::new(&bytes[start..end]);
        while delta.position() < (end - start) as u64 {
            let msg: ServerMessage = rmp_serde::from_read(&mut delta).unwrap();
            if matches!(msg, ServerMessage::Welcome3d { .. }) {
                session += 1;
            }
            model.apply(msg);
        }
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
            assert!(key.current(&model, session));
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
