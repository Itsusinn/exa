//! Run each case in a fresh release test process. Time CPU projection excluding protocol, setup and validation.
use super::*;
use std::{hint::black_box, time::Instant};

#[test]
#[ignore = "run the release CPU workload in isolation"]
fn coincident() {
    run(false);
}

#[test]
#[ignore = "run the release CPU workload in isolation"]
fn scattered() {
    run(true);
}

fn run(mixed: bool) {
    const FRAMES: usize = 10_000;
    const STEPS: usize = 32;
    let mut w = World::new(1, 1);
    let data = rows(MAX_ITEMS, mixed);
    let mut cache = Ground::default();
    w.stage(&data, &mut cache);
    w.paged(MAX_ITEMS);
    let frame = w.frame();
    let start = Instant::now();
    let work = cache.update(black_box(&frame));
    let build = start.elapsed();
    assert_eq!(work.built, MAX_ITEMS);
    let before = verify(&cache, &data);
    let batches = cache.batches().count();
    assert_eq!(batches, if mixed { 4 } else { 1 });
    let mut uploaded = cache.revision();
    w.delta(vec![]);
    let frame = w.frame();
    let start = Instant::now();
    for _ in 0..FRAMES {
        let work = black_box(cache.update(black_box(&frame)));
        assert_eq!(work, Work::default());
        let diff = black_box(cache.changes_since(Some(uploaded)));
        assert_eq!(diff.drops, Drops::Keep);
        assert!(!diff.replace_remains);
    }
    let stable = start.elapsed();
    assert_eq!(before, verify(&cache, &data));

    let mut elapsed = Vec::with_capacity(STEPS);
    let mut compared = 0;
    let mut writes = 0;
    for row in &data[..STEPS] {
        w.delta(vec![row.id]);
        let frame = w.frame();
        let start = Instant::now();
        let work = cache.update(black_box(&frame));
        let diff = black_box(cache.changes_since(Some(uploaded)));
        elapsed.push(start.elapsed());
        let Drops::Patch(edits) = diff.drops else {
            panic!("removal requires an incremental update");
        };
        assert_eq!((edits.len(), work.removed, work.built), (1, 1, 0));
        assert!(cache.get(row.id).is_none());
        compared += work.compared;
        writes += usize::from(edits[0].write.is_some());
        uploaded = cache.revision();
    }
    let after = verify(&cache, &data[STEPS..]);
    // Fix the digest of source-ordered IDs, coordinate bits and appearance keys. Timing does not affect the verdict.
    let expected = if mixed {
        (0x974a_1e92_c36d_dc48, 0xfc5c_9915_3bc6_781a)
    } else {
        (0x0921_7416_0876_71fb, 0x0296_3f9c_fc3c_f57c)
    };
    assert_eq!((before, after), expected);
    assert_eq!(compared, MAX_ITEMS * STEPS - STEPS * (STEPS - 1) / 2);
    assert_eq!(writes, STEPS);
    assert_eq!(cache.batches().count(), batches);
    let first = elapsed[0];
    elapsed.sort_unstable();
    let median = (elapsed[STEPS / 2 - 1] + elapsed[STEPS / 2]) / 2;
    let max = elapsed[STEPS - 1];
    eprintln!(
        "mixed={mixed} built={MAX_ITEMS} batches={batches} build={build:?} \
         stable_frames={FRAMES} stable_total={stable:?} stable_rows=0 \
         removals={STEPS} first={first:?} median={median:?} max={max:?} \
         compared={compared} writes={writes} remaining={} digest={before:016x}->{after:016x}",
        cache.len()
    );
}
