//! Recompute from the saved, non-rounded timestamps. No new world or worker jobs.
use super::*;

fn distribution(label: &str, values: impl Iterator<Item = u64>) {
    let mut v: Vec<_> = values.collect();
    if v.is_empty() {
        return;
    }
    v.sort_unstable();
    let rank = |n: usize| v[(v.len() * n).div_ceil(100) - 1] as f64 / 1e6;
    println!(
        "{label} n={} sum_ms={:.4} p50/95/99/max_ms={:.5}/{:.5}/{:.5}/{:.5}",
        v.len(),
        v.iter().sum::<u64>() as f64 / 1e6,
        rank(50),
        rank(95),
        rank(99),
        rank(100)
    );
}

// Sweep half-open intervals. Equal endpoints release a slot before the next start.
fn busy(intervals: impl Iterator<Item = (u64, u64)>, window: (u64, u64)) -> [u64; 3] {
    let mut events = Vec::new();
    for (a, b) in intervals {
        let (a, b) = (a.max(window.0), b.min(window.1));
        if a < b {
            events.extend([(a, true), (b, false)]);
        }
    }
    events.sort_unstable();
    let mut result = [0; 3];
    let mut active = 0;
    let mut prev = window.0;
    for (at, begin) in events {
        result[active] += at - prev;
        if begin {
            active += 1;
        } else {
            active -= 1;
        }
        assert!(active <= WORKERS);
        prev = at;
    }
    assert_eq!(active, 0);
    result[0] += window.1 - prev;
    result
}

#[test]
fn overlap_is_clipped_and_counted_once() {
    assert_eq!(
        busy([(1, 3), (2, 6), (3, 4), (9, 12)].into_iter(), (2, 10)),
        [3, 3, 2]
    );
}

#[test]
#[ignore = "read one completed R10_CPU directory from EXA_R10_RUN"]
fn report() -> Result<()> {
    let path = std::env::var("EXA_R10_RUN")?;
    let path = Path::new(&path);
    let read = |file: &str| fs::read(path.join(file));
    let s: serde_json::Value = serde_json::from_slice(&read("summary.json")?)?;
    let raw = read("ticks.json")?;
    let ticks: Vec<Tick> = serde_json::from_slice(&raw)?;
    let jobs: Vec<Batch> = serde_json::from_slice(&read("batches.json")?)?;
    let picks: Vec<(u64, u64, usize, usize)> = serde_json::from_slice(&read("picks.json")?)?;
    assert_eq!(s["ticks"], ticks.len());
    assert_eq!(s["batches"], jobs.len());
    let time = |key: &str| s[key].as_u64().unwrap();
    let ms = |a: &str, b: &str| (time(b) - time(a)) as f64 / 1e6;
    println!("pid={} debug={} create={:.4} login={:.4} spawn={:.4} near={:.4} hold={:.4} relogin={:.4} shutdown={:.4} ms",
        s["pid"],s["debug_assertions"],time("created") as f64/1e6,ms("login","registered"),ms("registered","tp"),
        ms("tp","near"),ms("full","hold_end"),ms("relogin","restored"),ms("shutdown","stopped"));
    for phase in ["spawn", "cold", "hold", "hot"] {
        let rows: Vec<_> = ticks.iter().filter(|t| t.phase == phase).collect();
        let total = |f: fn(&Delivery) -> usize| rows.iter().map(|t| f(&t.delivery)).sum::<usize>();
        let peak = |f: fn(&Tick) -> usize| rows.iter().map(|t| f(t)).max().unwrap();
        println!(
            "{phase} chunks={} unloads={} tiles={} bytes={} peak_live/far/jobs={}/{}/{} commits={}",
            total(|d| d.chunks),
            total(|d| d.unloads),
            total(|d| d.tiles),
            total(|d| d.bytes),
            peak(|t| t.delivery.live),
            peak(|t| t.delivery.far),
            peak(|t| t.jobs),
            rows.iter().map(|t| t.costs.commits).sum::<usize>()
        );
        if phase == "cold" || phase == "hot" {
            let start = time(if phase == "cold" { "tp" } else { "relogin" });
            let first = |f: fn(&Tick) -> bool| {
                let t = rows.iter().find(|t| t.center == FOREST && f(t)).unwrap();
                (t.received - start) as f64 / 1e6
            };
            println!(
                "near/first_root/81/full_ms={:.4}/{:.4}/{:.4}/{:.4}",
                first(|t| t.sections == 392),
                first(|t| t.roots > 0),
                first(|t| t.roots == 81),
                first(|t| t.targets == 581)
            );
        }
        distribution("tick", rows.iter().map(|t| t.world_ns + t.service_ns));
        distribution(
            "interval",
            rows.windows(2).map(|pair| pair[1].begin - pair[0].begin),
        );
        println!(
            "over_dt={}",
            rows.iter()
                .filter(
                    |t| t.world_ns + t.service_ns > ns(Duration::from_secs_f32(exa_simulation::DT))
                )
                .count()
        );
        distribution("world", rows.iter().map(|t| t.world_ns));
        distribution("stream", rows.iter().map(|t| t.stream_ns));
        distribution(
            "drain",
            rows.iter()
                .map(|t| t.received - t.begin - t.service_ns - t.world_ns),
        );
    }
    let peak: [usize; 4] = std::array::from_fn(|i| ticks.iter().map(|t| t.cache[i]).max().unwrap());
    let cols = || jobs.iter().flat_map(|b| &b.columns);
    let known = cols().filter(|c| c.known).count();
    let hot: Vec<_> = ticks.iter().filter(|t| t.phase == "hot").collect();
    assert_eq!(hot.iter().map(|t| t.delivery.tiles).sum::<usize>(), 581);
    assert_eq!(hot.iter().map(|t| t.delivery.chunks).sum::<usize>(), 392);
    assert!(hot.iter().all(|t| t.jobs == 0 && t.costs.commits == 0));
    assert!(picks
        .iter()
        .filter(|p| p.0 >= time("relogin"))
        .all(|p| p.2 == 0 && p.3 == distant::CACHE_PATCHES));
    assert_eq!(known, ticks.iter().map(|t| t.costs.copies).sum::<usize>());
    assert_eq!(cols().count(), picks.iter().map(|p| p.2).sum::<usize>());
    assert!(jobs.iter().all(|b| b.queued <= b.begin
        && b.begin <= b.end
        && b.end <= b.reaped
        && b.columns
            .iter()
            .map(|c| c.reduce_ns + c.source_ns)
            .sum::<u64>()
            <= b.end - b.begin));
    let distinct = cols().map(|c| c.key).collect::<BTreeSet<_>>().len();
    let lanes = busy(
        jobs.iter().map(|b| (b.begin, b.end)),
        (time("tp"), time("full")),
    );
    println!("columns={} known={known} unique={distinct} cache_peak={peak:?} cold_0/1/2_workers_ns={lanes:?}",cols().count());
    distribution(
        "commit_ticks",
        ticks
            .iter()
            .filter(|t| t.costs.commits > 0)
            .map(|t| t.costs.commit_ns),
    );
    distribution(
        "copy_ticks",
        ticks
            .iter()
            .filter(|t| t.costs.copies > 0)
            .map(|t| t.costs.copy_ns),
    );
    distribution("pick", picks.iter().map(|p| p.1));
    distribution("queue", jobs.iter().map(|b| b.begin - b.queued));
    distribution("work", jobs.iter().map(|b| b.end - b.begin));
    distribution("preview", cols().filter(|c| !c.known).map(|c| c.source_ns));
    distribution(
        "known_move",
        cols().filter(|c| c.known).map(|c| c.source_ns),
    );
    distribution("reduce", cols().map(|c| c.reduce_ns));
    distribution("reap", jobs.iter().map(|b| b.reaped - b.end));
    distribution("apply", jobs.iter().map(|b| b.apply_ns));
    distribution("complete", jobs.iter().map(|b| b.complete_ns));
    Ok(())
}
