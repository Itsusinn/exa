//! Partition complete observations. Process totals are a separate view.
use super::{alignment::Stage, Observation, Sample, Trace};
use serde_json::{json, Value};
use std::collections::BTreeMap;

#[derive(Default)]
struct Engine {
    count: usize,
    busy: u64,
    elapsed: u64,
    peak: f64,
}

#[derive(Default)]
struct Group {
    points: Vec<usize>,
    intervals: Vec<usize>,
}

fn fraction(n: u64, d: Option<u64>) -> Option<f64> {
    d.filter(|&v| v > 0).map(|v| n as f64 / v as f64)
}
fn cpu(user: u64, kernel: u64, wall: u64) -> Value {
    json!({"user_100ns":user,"kernel_100ns":kernel,"wall_100ns":wall,"cores":fraction(user+kernel,Some(wall))})
}
fn delta(a: &Sample, b: &Sample) -> [u64; 3] {
    [
        b.times.user_100ns - a.times.user_100ns,
        b.times.kernel_100ns - a.times.kernel_100ns,
        b.begin.ft - a.begin.ft,
    ]
}

impl Group {
    fn stats(&self, s: &[Sample], obs: &[Observation], span: Option<u64>) -> Value {
        let mut vram = BTreeMap::<&str, [u64; 2]>::new();
        let mut memory = None::<[u64; 2]>;
        let mut states = BTreeMap::new();
        let mut memory_points = 0;
        for &i in &self.points {
            *states.entry(&s[i].gpu_state).or_insert(0usize) += 1;
            let m = &s[i].memory;
            let peak = memory.get_or_insert([0; 2]);
            peak[0] = peak[0].max(m.working_set_bytes);
            peak[1] = peak[1].max(m.private_bytes);
            memory_points += usize::from(!obs[i].memory_bytes.is_empty());
            for (key, [dedicated, shared]) in &obs[i].memory_bytes {
                let pair = vram.entry(key).or_default();
                pair[0] = pair[0].max(*dedicated);
                pair[1] = pair[1].max(*shared);
            }
        }
        let mut engines = BTreeMap::<&str, Engine>::new();
        let (mut user, mut kernel, mut wall) = (0, 0, 0);
        let mut gpu_count = 0;
        // Sums are subsets of monotone, disjoint differences, each bounded
        // by the final counter. No first sample or exit extrapolation.
        for &i in &self.intervals {
            let [u, k, w] = delta(&s[i - 1], &s[i]);
            user += u;
            kernel += k;
            wall += w;
            gpu_count += usize::from(!obs[i].rates.is_empty());
            for (key, rate) in &obs[i].rates {
                let e = engines.entry(key).or_default();
                e.count += 1;
                e.busy += rate.busy_100ns;
                e.elapsed += rate.elapsed_100ns;
                e.peak = e.peak.max(rate.percent);
            }
        }
        let engines = engines
            .into_iter()
            .map(|(name, e)| {
                (
                    name,
                    json!({"intervals":e.count,
            "busy_100ns":e.busy,"elapsed_100ns":e.elapsed,"coverage":fraction(e.elapsed,span),
            "weighted_percent":100.*e.busy as f64/e.elapsed as f64,"peak_percent":e.peak}),
                )
            })
            .collect::<BTreeMap<_, _>>();
        let status = if self.points.is_empty() && self.intervals.is_empty() {
            "empty"
        } else if self.intervals.is_empty() {
            "points_only"
        } else if gpu_count == 0 {
            "no_gpu_rate"
        } else {
            "partial"
        };
        json!({"status":status,"span_100ns":span,"points":self.points.len(),"states":states,
            "memory_peak_bytes":memory,"vram_points":memory_points,"vram_peak_bytes":vram,
            "cpu_intervals":self.intervals.len(),"cpu":(wall>0).then(||cpu(user,kernel,wall)),
            "cpu_coverage":fraction(wall,span),"gpu_intervals":gpu_count,"engines":engines})
    }
}

pub fn aggregate(
    t: &Trace,
    obs: &[Observation],
    stages: &[Stage],
    ranges: &[Option<[u64; 2]>],
) -> Value {
    // Optional overlapping views use the same guarded windows as the main partition.
    let mut views: Vec<_> = ranges.iter().map(|_| Group::default()).collect();
    let mut assign = |i, [lo, hi]: [u64; 2], interval: bool| {
        for (range, g) in ranges.iter().zip(&mut views) {
            if range.is_some_and(|[a, b]| a <= lo && hi <= b) {
                if interval {
                    g.intervals.push(i);
                } else {
                    g.points.push(i);
                }
            }
        }
    };
    let f = &t.final_times;
    let life = f.exited_filetime_100ns - f.created_filetime_100ns;
    let s = &t.samples;
    let mut groups: Vec<_> = stages.iter().map(|_| Group::default()).collect();
    let mut all = Group::default();
    let mut uncertain = Group::default();
    let mut details = Vec::new();
    let mut previous = None::<[u64; 2]>;
    let locate = |window| stages.iter().position(|stage| stage.contains(window));
    let boundaries = |window| {
        stages
            .iter()
            .enumerate()
            .filter_map(|(i, stage)| stage.touches(window).then_some(i))
            .collect::<Vec<_>>()
    };
    for (i, (sample, o)) in s.iter().zip(obs).enumerate() {
        // Include the measured call, precise-clock brackets and any earlier
        // or later engine timer. PDH local timestamps never enter this union.
        let window = [
            o.window_100ns[0].min(sample.begin.ft.saturating_sub(sample.begin.guard())),
            o.window_100ns[1].max(sample.end.ft + sample.end.guard()),
        ];
        assign(i, window, false);
        let point = locate(window);
        all.points.push(i);
        point
            .map(|j| &mut groups[j])
            .unwrap_or(&mut uncertain)
            .points
            .push(i);
        let mut interval = Value::Null;
        if let Some(prev) = previous {
            let outer = [prev[0].min(window[0]), prev[1].max(window[1])];
            assign(i, outer, true);
            let stage = locate(outer);
            all.intervals.push(i);
            stage
                .map(|j| &mut groups[j])
                .unwrap_or(&mut uncertain)
                .intervals
                .push(i);
            let [u, k, w] = delta(&s[i - 1], sample);
            interval = json!({"stage":stage,"boundaries":boundaries(outer),"window_100ns":outer,"cpu":cpu(u,k,w),"engines":o.rates});
        }
        details.push(
            json!({"index":i,"stage":point,"boundaries":boundaries(window),"window_100ns":window,
            "begin":sample.begin,"end":sample.end,"times":sample.times,"memory":sample.memory,
            "gpu_state":sample.gpu_state,"vram_bytes":o.memory_bytes,"interval":interval}),
        );
        previous = Some(window);
    }
    let parts = groups
        .iter()
        .zip(stages)
        .map(|(g, stage)| {
            let span = stage.safe_100ns.map(|[a, b]| b - a);
            json!({"bounds":stage,"observations":g.stats(s,obs,span)})
        })
        .collect::<Vec<_>>();
    let last = &s[s.len() - 1].memory;
    let total = all.stats(s, obs, Some(life));
    let mut report = json!({"status":"aligned_partial","final_times":f,"process_cpu":cpu(f.user_100ns,f.kernel_100ns,life),
        "system_peaks_bytes":[last.peak_working_set_bytes,last.peak_pagefile_bytes],
        "observations":total,"stages":parts,"details":details,
        "unassigned":{"points":uncertain.points,"intervals":uncertain.intervals,
            "observations":uncertain.stats(s,obs,None)}});
    if !ranges.is_empty() {
        let parts = views.iter().zip(ranges).map(|(g, range)| {
            let span = range.map(|[a, b]| b - a);
            json!({
                "safe_100ns": range, "indices": g.points, "endpoints": g.intervals,
                "observations": g.stats(s, obs, span)
            })
        });
        report["ranges"] = Value::Array(parts.collect());
    }
    report
}
