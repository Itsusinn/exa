//! Validate the v2 raw trace before using any of its summary fields.
#[path = "alignment.rs"]
pub mod alignment;
#[path = "counters.rs"]
mod counters;
#[path = "coverage.rs"]
mod coverage;

use alignment::Anchor;
use anyhow::{ensure, Context, Result};
use counters::{Gpu, Observation};
use serde::{Deserialize, Serialize};
use serde_json::{json, Value};

const INTERVAL_MS: u64 = 75;
const PERIOD: u64 = INTERVAL_MS * 10_000;

#[derive(Deserialize)]
struct Record {
    window_pid: u32,
    launch: Anchor,
    bound: Anchor,
    discovery: Anchor,
    job_empty: Anchor,
    trace: Trace,
}
#[derive(Deserialize)]
struct Trace {
    setup_begin: Anchor,
    setup_end: Anchor,
    setup_cpu_100ns: u64,
    sampler_cpu_100ns: u64,
    setup_error: Value,
    unnamed_adapter_status: Vec<i32>,
    luid: String,
    discarded_exit_overlap: Value,
    samples: Vec<Sample>,
    exit_seen: Anchor,
    final_times: Times,
}
#[derive(Deserialize, Serialize)]
struct Times {
    created_filetime_100ns: u64,
    exited_filetime_100ns: u64,
    user_100ns: u64,
    kernel_100ns: u64,
}
impl Times {
    fn follows(&self, p: &Self) -> bool {
        self.user_100ns >= p.user_100ns && self.kernel_100ns >= p.kernel_100ns
    }
}
#[derive(Deserialize, Serialize)]
struct Memory {
    working_set_bytes: u64,
    private_bytes: u64,
    peak_working_set_bytes: u64,
    peak_pagefile_bytes: u64,
}
#[derive(Deserialize)]
struct Sample {
    index: usize,
    begin: Anchor,
    end: Anchor,
    times: Times,
    memory: Memory,
    errors: Vec<String>,
    gpu: Gpu,
    gpu_state: String,
}

fn check_clocks(r: &Record) -> Result<Value> {
    let t = &r.trace;
    let created = t.final_times.created_filetime_100ns;
    let exit = t.final_times.exited_filetime_100ns;
    let mut anchors = vec![
        t.setup_begin,
        t.setup_end,
        r.launch,
        r.bound,
        r.discovery,
        r.job_empty,
    ];
    ensure!(
        anchors.windows(2).all(|a| a[1].follows(a[0]))
            && (r.launch.ft..=r.bound.ft).contains(&created)
            && (r.discovery.ft..=r.job_empty.ft).contains(&exit)
            && created < exit
            && exit <= t.exit_seen.ft,
        "process lifetime"
    );
    let mut last = r.bound;
    for s in &t.samples {
        ensure!(
            s.begin.follows(last) && s.end.follows(s.begin) && s.end.ft <= exit,
            "sample {} lifetime",
            s.index
        );
        anchors.extend([s.begin, s.end]);
        last = s.end;
    }
    ensure!(r.job_empty.follows(last), "job drained before sample");
    if !t.discarded_exit_overlap.is_null() {
        let [a, b]: [Anchor; 2] = serde_json::from_value(t.discarded_exit_overlap.clone())?;
        ensure!(a.follows(last) && b.follows(a), "discarded call order");
        anchors.extend([a, b]);
        last = b;
    }
    ensure!(t.exit_seen.follows(last), "exit observation");
    anchors.push(t.exit_seen);
    alignment::sampler_clock(anchors)
}

fn validate(r: &Record) -> Result<(Value, Vec<Observation>)> {
    let t = &r.trace;
    let f = &t.final_times;
    let created = f.created_filetime_100ns;
    let exit = f.exited_filetime_100ns;
    f.user_100ns
        .checked_add(f.kernel_100ns)
        .context("CPU overflow")?;
    ensure!(
        t.setup_error.is_null()
            && t.sampler_cpu_100ns >= t.setup_cpu_100ns
            && t.unnamed_adapter_status.iter().all(|&x| x != 0),
        "sampler setup"
    );
    let prefix = counters::prefix(r.window_pid, &t.luid)?;
    let mut observations = Vec::new();
    let mut gaps = Vec::new();
    let mut busy = 0;
    let mut warmups = Vec::new();
    let mut absent = Vec::new();
    let mut memory = Vec::new();
    let mut rates = Vec::new();
    let mut active = Vec::new();
    for (i, s) in t.samples.iter().enumerate() {
        let m = &s.memory;
        ensure!(
            s.index == i
                && s.errors.is_empty()
                && s.times.created_filetime_100ns == created
                && s.times.exited_filetime_100ns == 0
                && f.follows(&s.times)
                && m.working_set_bytes <= m.peak_working_set_bytes
                && m.private_bytes <= m.peak_pagefile_bytes,
            "sample {i} process counters"
        );
        let prev = t.samples[..i].last();
        if let Some(p) = prev {
            let dt = s.begin.before - p.begin.before;
            ensure!(
                dt > 0
                    && dt <= INTERVAL_MS * 2000
                    && s.begin.ft > p.begin.ft
                    && s.times.follows(&p.times)
                    && m.peak_working_set_bytes >= p.memory.peak_working_set_bytes
                    && m.peak_pagefile_bytes >= p.memory.peak_pagefile_bytes,
                "sample {i} gap or counter regression"
            );
            gaps.push(dt);
        }
        busy += s.end.after - s.begin.before;
        let obs = Gpu::check(s, prev, &prefix).with_context(|| format!("GPU sample {i}"))?;
        ensure!(
            obs.window_100ns[0] >= created && obs.window_100ns[1] <= exit,
            "GPU sample {i} outside process"
        );
        if !obs.memory_bytes.is_empty() {
            memory.push(i);
        }
        if !obs.rates.is_empty() {
            rates.push(i);
            if obs.rates.values().any(|v| v.busy_100ns > 0) {
                active.push(i);
            }
        } else if s.gpu_state == "warmup" {
            warmups.push(i);
        } else {
            absent.push(i);
        }
        observations.push(obs);
    }
    let pre = t
        .samples
        .iter()
        .take_while(|s| s.end.after < r.discovery.before)
        .count();
    ensure!(
        pre > 0
            && warmups.len() == 1
            && rates.len() >= 2
            && !active.is_empty()
            && memory.windows(2).all(|a| a[0] + 1 == a[1]),
        "incomplete or interrupted trace"
    );
    gaps.sort_unstable();
    let summary = json!({"available":true,"count":t.samples.len(),"whole_process_coverage":false,
        "creation_to_window_100ns":r.discovery.ft-created,"pre_window_samples":pre,
        "gpu_memory_contiguous":true,"first_memory_index":memory.first(),"last_memory_index":memory.last(),
        "first_rate_index":rates.first(),"last_rate_index":rates.last(),"first_active_index":active.first(),
        "gpu_absent_indices":absent,"gpu_warmup_indices":warmups,"gpu_invalid_indices":[],
        "last_rate_to_exit_100ns":exit-t.samples[rates[rates.len()-1]].end.ft,
        "rate_samples":rates.len(),"active_samples":active.len(),
        "interval_min_us":gaps.first(),"interval_median_us":gaps[gaps.len()/2],"interval_max_us":gaps.last(),
        "over_two_intervals":0,"sampling_wall_us":busy,
        "creation_to_first_100ns":t.samples[0].begin.ft-created,
        "last_to_exit_100ns":exit-t.samples[t.samples.len()-1].end.ft});
    Ok((summary, observations))
}

pub fn report(raw: Option<&Value>, result: &Value, godot: bool) -> Result<Value> {
    let Some(raw) = raw else {
        return Ok(Value::Null);
    };
    report_with(raw, |created, exit| {
        let (host, stages) = alignment::stages(result, godot, created, exit)?;
        Ok((host, stages, Vec::new()))
    })
}

pub type Timeline = (Value, Vec<alignment::Stage>, Vec<Option<[u64; 2]>>);

pub fn report_with(
    raw: &Value,
    timeline: impl FnOnce(u64, u64) -> Result<Timeline>,
) -> Result<Value> {
    ensure!(
        raw.get("error").is_none()
            && raw["interval_ms"] == INTERVAL_MS
            && raw["paths"] == json!(counters::PATHS),
        "v2 sampling configuration"
    );
    let r: Record = serde_json::from_value(raw.clone())?;
    let sampler = check_clocks(&r)?;
    let (summary, obs) = validate(&r)?;
    ensure!(
        summary == raw["summary"],
        "v2 summary differs from raw samples"
    );
    let t = &r.trace;
    let f = &t.final_times;
    let (host, stages, ranges) = timeline(f.created_filetime_100ns, f.exited_filetime_100ns)?;
    let mut report = coverage::aggregate(t, &obs, &stages, &ranges);
    report["clocks"] = json!({"host":host,"sampler":sampler});
    report["summary"] = summary;
    report["sampler"] = json!({"interval_ms":raw["interval_ms"],"luid":t.luid,"unnamed_adapter_status":t.unnamed_adapter_status,
        "setup_begin":t.setup_begin,"setup_end":t.setup_end,"setup_cpu_100ns":t.setup_cpu_100ns,
        "sampler_cpu_100ns":t.sampler_cpu_100ns,"discarded_exit_overlap":t.discarded_exit_overlap,
        "launch":r.launch,"bound":r.bound,"discovery":r.discovery,"exit_seen":t.exit_seen,"job_empty":r.job_empty});
    Ok(report)
}

#[cfg(test)]
#[path = "resource_tests.rs"]
mod tests;
