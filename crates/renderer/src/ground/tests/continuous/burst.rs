//! Exercise the input window without waiting for each pickup to finish.
use super::*;
use exa_protocol::{PlayerInput, MAX_PENDING_INPUTS};
use std::collections::BTreeMap;

fn burst(
    scenario: Scenario,
    game: &mut Controller,
    ground: &mut Ground,
    source: u64,
) -> Result<()> {
    let total = ITEM_STACK_LIMIT as usize;
    let mut mirror: BTreeMap<_, _> = ground
        .batches()
        .map(|b| (b.kind.clone(), b.instances.clone()))
        .collect();
    let mut submitted = Vec::new();
    let mut latencies = Vec::new();
    let mut projections = Vec::new();
    let mut rejected = 0;
    let mut largest = 0;
    let start = Instant::now();
    while latencies.len() < total {
        ensure!(
            start.elapsed() < Duration::from_secs(10),
            "Pickup queue stalled"
        );
        let before = latencies.len();
        let sending = submitted.len() < total;
        let prior = game.frame().world;
        let saturated = (sending && prior.pending.len() == MAX_PENDING_INPUTS)
            .then(|| (prior.body, prior.pending.clone()));
        let sent_at = Instant::now();
        if sending {
            press(game)?;
        } else {
            thread::sleep(Duration::from_millis(2));
            quiet(game.tick(0.))?;
        }
        let frame = game.frame();
        let w = frame.world;
        ensure!(
            frame.flow == Flow::World
                && frame.connected
                && frame.local_running
                && frame.frontier_source == Some(source)
                && game.capture() == Capture::Captured
        );
        let ack = w.last_ack() as usize;
        ensure!((before..=submitted.len()).contains(&ack));
        let depth = w.pending.len();
        ensure!(depth <= MAX_PENDING_INPUTS);
        for (offset, &(seq, input)) in w.pending.iter().enumerate() {
            ensure!(
                seq as usize == ack + offset + 1
                    && input
                        == PlayerInput {
                            pickup: true,
                            yaw: input.yaw,
                            pitch: input.pitch,
                            ..Default::default()
                        }
            );
        }
        let full = submitted.len() - ack == MAX_PENDING_INPUTS;
        if sending {
            if full {
                ensure!(frame.status == "Waiting for server input acknowledgement");
                let (body, pending) = saturated.context("Unexpected full window")?;
                ensure!(w.body == body && w.pending == pending);
                rejected += 1;
            } else {
                submitted.push(sent_at);
            }
        }
        ensure!(ack + depth == submitted.len());
        ensure!(w.ground_items().len() == MAX_ITEMS - ack);
        scenario.bag(&frame, ack, ack as u64)?;
        let previous = ground.revision();
        let update = Instant::now();
        let work = ground.update(&frame.render());
        let changes = ground.changes_since(Some(previous));
        let published = Instant::now();
        ensure!(ground.len() == MAX_ITEMS - ack && !changes.replace_remains);
        let removed = ack - before;
        if removed == 0 {
            ensure!(work == Work::default() && changes.drops == Drops::Keep);
        } else {
            let Drops::Patch(patches) = changes.drops else {
                anyhow::bail!("Expected patches for {removed} pickups")
            };
            ensure!(
                patches.len() == removed
                    && work.removed == removed
                    && work.built == 0
                    && work.compared <= 18 * removed
            );
            for (step, patch) in (before..ack).zip(patches) {
                let key = scenario.keys()[step % scenario.keys().len()];
                let id = scenario.target(step) as u32;
                let batch = mirror.get_mut(key).context("Missing batch")?;
                ensure!(
                    patch.kind == key && batch.get(patch.index).is_some_and(|row| row.id == id)
                );
                batch.swap_remove(patch.index);
                ensure!(
                    batch.len() == patch.len
                        && batch.get(patch.index).copied() == patch.write
                        && ground.get(id).is_none()
                );
                latencies.push(published - submitted[step]);
            }
            largest = largest.max(removed);
            projections.push(published - update);
            eprintln!("Acknowledged {ack}, removed {removed}, pending {depth}");
        }
        if full && sending {
            // Let the authority execute multiple queued inputs before the next host frame.
            thread::sleep(Duration::from_millis(120));
        }
    }
    ensure!(
        rejected > 0 && largest > 1,
        "Did not exercise backpressure and coalescing"
    );
    ensure!(ground.batches().count() == mirror.len());
    for batch in ground.batches() {
        ensure!(mirror.get(&batch.kind) == Some(&batch.instances));
    }
    verify_idle(game, ground, scenario, source, total)?;
    eprintln!("Accepted {total}, rejected {rejected}, largest update {largest}");
    for (name, mut times) in [
        ("input_to_publication", latencies),
        ("projection", projections),
    ] {
        let n = times.len();
        times.sort_unstable();
        eprintln!(
            "{name} n={n} p50={:?} p95={:?} max={:?}",
            times[n.div_ceil(2) - 1],
            times[(95 * n).div_ceil(100) - 1],
            times[n - 1]
        );
    }
    Ok(())
}

fn verify_idle(
    game: &mut Controller,
    ground: &mut Ground,
    scenario: Scenario,
    source: u64,
    total: usize,
) -> Result<()> {
    let start = Instant::now();
    quiet(game.tick(1. / 30.))?;
    ensure!(game.take_gesture().is_none());
    let frame = game.frame();
    ensure!(frame.world.pending.len() == 1);
    let (seq, input) = frame.world.pending[0];
    ensure!(seq as usize == total + 1 && !input.pickup);
    loop {
        quiet(game.tick(0.))?;
        let f = game.frame();
        ensure!(
            start.elapsed() < Duration::from_secs(5)
                && f.frontier_source == Some(source)
                && f.connected
                && f.local_running
                && f.world.last_ack() <= seq
                && ground.update(&f.render()) == Work::default()
        );
        scenario.bag(&f, total, total as u64)?;
        if f.world.last_ack() == seq && f.world.pending.is_empty() {
            break;
        }
        thread::sleep(Duration::from_millis(2));
    }
    Ok(())
}

#[test]
#[ignore = "Requires a fresh EXA_PICKUP_RUN from seed_mixed"]
fn queued_pickups() -> Result<()> {
    play(Scenario { mixed: true }, burst)
}
