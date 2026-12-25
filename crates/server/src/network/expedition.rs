//! Real authority tick, distant workers and checkpoint writer. Bounded sinks
//! replace sockets and rendering so we can measure server time separately.
use super::{checkpoint::Checkpoints, distant::Service, VoxelWorld};
use exa_protocol::GameMode;
use std::{
    path::Path,
    time::{Duration, Instant},
};
use tokio::sync::mpsc;

#[tokio::test]
#[ignore = "paced multi-town exploration with concurrent disk and preview work"]
async fn expedition_streaming() -> anyhow::Result<()> {
    let root = Path::new(env!("CARGO_MANIFEST_DIR")).join("../../target/r3f");
    std::fs::create_dir_all(&root)?;
    let dir = tempfile::tempdir_in(root)?;
    let path = dir.path().join("towns.bin");
    let mut stops = VoxelWorld::expedition_stops();
    stops.push([stops[0][1], stops[0][0]]);
    let mut world = VoxelWorld::open_or_create(&path, GameMode::Sandbox)?;
    let mut peers = Vec::new();
    for id in 1..=2 {
        let (tx, rx) = mpsc::channel(256);
        let (ftx, frx) = mpsc::channel(crate::voxel::distant::FAR_QUEUE_CAPACITY);
        world.register_profile(id, [id as u8; 16], format!("Traveler{id}"), tx)?;
        world.attach_distant_sender(id, ftx)?;
        peers.push((rx, frx));
    }
    let mut far = Service::default();
    let mut saves = Checkpoints::default();
    let mut clock = tokio::time::interval(Duration::from_secs_f32(exa_simulation::DT));
    clock.set_missed_tick_behavior(tokio::time::MissedTickBehavior::Skip);
    let mut ticks = Vec::new();
    let mut sent = [0; 2];
    let mut peak = [0; 4];
    let mut road_peak = [0; 3];
    let mut completions = 0;
    let mut inventory = world.expedition_inventory().clone();
    let started = Instant::now();
    for (visit, targets) in stops.into_iter().enumerate() {
        for (id, [x, z]) in (1..=2).zip(targets) {
            world.chat(id, format!("/tp {} 110 {}", x as f32 + 0.5, z as f32 + 0.5))?;
        }
        let mut elapsed = 0;
        loop {
            tokio::select! {
                _ = clock.tick() => {
                    let begin = Instant::now();
                    saves.reap();
                    world.tick();
                    far.tick(&mut world);
                    if elapsed == 60 {
                        saves.request();
                    }
                    saves.start(&world);
                    ticks.push(begin.elapsed());
                    elapsed += 1;
                    for (i, (rx, frx)) in peers.iter_mut().enumerate() {
                        while rx.try_recv().is_ok() {}
                        while frx.try_recv().is_ok() {
                            sent[i] += 1;
                        }
                    }
                    for (max, n) in peak.iter_mut().zip(world.distant_occupancy()) {
                        *max = (*max).max(n);
                    }
                    for (max, n) in road_peak.iter_mut().zip(world.road_occupancy()) {
                        *max = (*max).max(n);
                    }
                    let ready = (1..=2).zip(targets).all(|(id, pos)| world.reached_town(id, pos));
                    if elapsed >= 150 && ready {
                        break
                    }
                    assert!(elapsed < 900, "stalled {targets:?}");
                }
                Some(outputs) = far.next(), if far.running() => {
                    completions += outputs.len();
                    far.complete(&mut world, outputs);
                }
            }
        }
        let current = world.expedition_inventory();
        assert!(inventory.iter().all(|(k, v)| current.get(k) == Some(v)));
        if visit < 12 {
            assert!(current.len() > inventory.len());
        } else {
            assert_eq!(current, &inventory);
        }
        inventory = current.clone();
        let compact = world
            .terrain
            .blocks
            .values()
            .filter(|s| s.is_compact())
            .count();
        println!(
            "visit={visit} targets={targets:?} ticks={elapsed} stock={} sections={} compact={compact} far={sent:?}",
            inventory.len(), world.terrain.blocks.len()
        );
    }
    ticks.sort_unstable();
    let percentile = |n: usize| ticks[(ticks.len() * n).div_ceil(100) - 1];
    let over = ticks
        .iter()
        .filter(|&&t| t > Duration::from_secs_f32(exa_simulation::DT))
        .count();
    println!(
        "ticks={} wall={:?} p50={:?} p95={:?} p99={:?} max={:?} over33ms={over} completed={completions} far_peak={peak:?} roads={road_peak:?}",
        ticks.len(), started.elapsed(), percentile(50), percentile(95), percentile(99), ticks.last().unwrap()
    );
    assert!(sent.iter().all(|&n| n > 0) && world.cold_preview_count() > 0);
    saves.finish().await;
    // The previous background checkpoint must be a complete readable snapshot.
    let previous = VoxelWorld::load(&path)?;
    assert_eq!(previous.expedition_inventory(), &inventory);
    assert_ne!(previous.clock(), world.clock());
    drop(previous);
    saves.request();
    saves.start(&world);
    saves.finish().await;
    let time = world.clock();
    let columns = world.terrain.columns();
    drop(far);
    drop(world);
    let other = VoxelWorld::open_or_create(&dir.path().join("other.bin"), GameMode::Survival)?;
    assert!(other.expedition_inventory().len() < inventory.len());
    assert_eq!(other.distant_occupancy(), [0; 4]);
    drop(other);
    let loaded = VoxelWorld::open_or_create(&path, GameMode::Survival)?;
    assert_eq!(loaded.mode(), GameMode::Sandbox);
    assert_eq!(loaded.clock(), time);
    assert_eq!(loaded.terrain.columns(), columns);
    assert_eq!(loaded.expedition_inventory(), &inventory);
    assert_eq!(loaded.distant_occupancy(), [0; 4]);
    Ok(())
}
