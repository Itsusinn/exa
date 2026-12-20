//! D1a: no queries or disk I/O on the job polling path.
#[path = "counters.rs"]
mod counters;
use anyhow::{ensure, Context, Result};
use counters::{Gpu, Query};
use exa_render_scene::Package;
use serde::Serialize;
use serde_json::{json, Value};
use std::{
    io,
    mem::size_of,
    os::windows::io::{AsRawHandle, OwnedHandle},
    sync::mpsc,
    time::{Duration, Instant},
};
use windows_sys::Win32::{
    Foundation::*,
    System::{ProcessStatus::*, SystemInformation::GetSystemTimePreciseAsFileTime, Threading::*},
};

const INTERVAL_MS: u32 = 75;
fn ticks(t: FILETIME) -> u64 {
    (u64::from(t.dwHighDateTime) << 32) | u64::from(t.dwLowDateTime)
}

#[derive(Serialize, Clone, Copy, Default)]
struct Anchor {
    before_us: u64,
    filetime_100ns: u64,
    after_us: u64,
}
fn anchor(origin: Instant) -> Anchor {
    let before_us = origin.elapsed().as_micros() as u64;
    let mut ft = FILETIME::default();
    // SAFETY: writable FILETIME. Bracket the call with the same monotonic clock.
    unsafe {
        GetSystemTimePreciseAsFileTime(&mut ft);
    }
    Anchor {
        before_us,
        filetime_100ns: ticks(ft),
        after_us: origin.elapsed().as_micros() as u64,
    }
}
impl Anchor {
    fn follows(&self, prev: &Self) -> bool {
        self.before_us >= prev.after_us
            && self.after_us >= self.before_us
            && self.filetime_100ns >= prev.filetime_100ns
    }
}

#[derive(Serialize, Default, Copy, Clone)]
struct Times {
    created_filetime_100ns: u64,
    exited_filetime_100ns: u64,
    user_100ns: u64,
    kernel_100ns: u64,
}
fn times(process: &OwnedHandle) -> Result<Times> {
    let [mut c, mut e, mut k, mut u] = [FILETIME::default(); 4];
    // SAFETY: valid retained handle and distinct writable FILETIMEs.
    if unsafe { GetProcessTimes(process.as_raw_handle(), &mut c, &mut e, &mut k, &mut u) } == 0 {
        return Err(io::Error::last_os_error()).context("process times");
    }
    Ok(Times {
        created_filetime_100ns: ticks(c),
        exited_filetime_100ns: ticks(e),
        user_100ns: ticks(u),
        kernel_100ns: ticks(k),
    })
}
fn thread_cpu() -> Result<u64> {
    let [mut c, mut e, mut k, mut u] = [FILETIME::default(); 4];
    // SAFETY: current thread pseudo-handle only used here.
    if unsafe { GetThreadTimes(GetCurrentThread(), &mut c, &mut e, &mut k, &mut u) } == 0 {
        return Err(io::Error::last_os_error()).context("sampler times");
    }
    Ok(ticks(u) + ticks(k))
}
#[derive(Serialize)]
struct Memory {
    working_set_bytes: usize,
    peak_working_set_bytes: usize,
    private_bytes: usize,
    peak_pagefile_bytes: usize,
}
fn memory(process: &OwnedHandle) -> Result<Memory> {
    let mut m = PROCESS_MEMORY_COUNTERS_EX::default();
    let size = size_of::<PROCESS_MEMORY_COUNTERS_EX>() as u32;
    // SAFETY: extended layout indicated by size. Process is held for the entire read.
    if unsafe { K32GetProcessMemoryInfo(process.as_raw_handle(), (&raw mut m).cast(), size) } == 0 {
        return Err(io::Error::last_os_error()).context("process memory");
    }
    Ok(Memory {
        working_set_bytes: m.WorkingSetSize,
        peak_working_set_bytes: m.PeakWorkingSetSize,
        private_bytes: m.PrivateUsage,
        peak_pagefile_bytes: m.PeakPagefileUsage,
    })
}
fn exited(process: &OwnedHandle, ms: u32) -> Result<bool> {
    // SAFETY: the duplicated process handle has SYNCHRONIZE access.
    match unsafe { WaitForSingleObject(process.as_raw_handle(), ms) } {
        WAIT_OBJECT_0 => Ok(true),
        WAIT_TIMEOUT => Ok(false),
        _ => Err(io::Error::last_os_error()).context("window wait"),
    }
}

#[derive(Serialize)]
struct Sample {
    index: usize,
    begin: Anchor,
    times: Times,
    memory: Option<Memory>,
    gpu: Option<Gpu>,
    gpu_state: &'static str,
    errors: Vec<String>,
    end: Anchor,
}
#[derive(Serialize, Default)]
struct Trace {
    setup_begin: Anchor,
    setup_end: Anchor,
    luid: Option<String>,
    unnamed_adapter_status: Vec<i32>,
    setup_error: Option<String>,
    samples: Vec<Sample>,
    discarded_exit_overlap: Option<[Anchor; 2]>,
    exit_seen: Anchor,
    final_times: Times,
    sampler_cpu_100ns: u64,
}
fn collect(origin: Instant, pid: u32, process: OwnedHandle, adapter: &str) -> Result<Trace> {
    let mut trace = Trace {
        setup_begin: anchor(origin),
        ..Trace::default()
    };
    let query = match Query::new(pid, adapter) {
        Ok(q) => {
            trace.luid = Some(q.luid.clone());
            trace.unnamed_adapter_status = q.unnamed_status.clone();
            Some(q)
        }
        Err(e) => {
            trace.setup_error = Some(format!("{e:#}"));
            None
        }
    };
    trace.setup_end = anchor(origin);
    while !exited(&process, 0)? {
        let start = Instant::now();
        let begin = anchor(origin);
        let times = times(&process)?;
        let mut errors = Vec::new();
        let memory = memory(&process)
            .map_err(|e| errors.push(format!("{e:#}")))
            .ok();
        let gpu = query.as_ref().and_then(|q| {
            q.read(trace.samples.last().and_then(|s| s.gpu.as_ref()))
                .map_err(|e| errors.push(format!("{e:#}")))
                .ok()
        });
        let end = anchor(origin);
        if exited(&process, 0)? || times.exited_filetime_100ns != 0 {
            trace.discarded_exit_overlap = Some([begin, end]);
            break;
        }
        let gpu_state = gpu.as_ref().map_or("unavailable", |g| {
            g.state(
                trace.samples.last().and_then(|s| s.gpu.as_ref()),
                begin.filetime_100ns,
                end.filetime_100ns,
            )
        });
        trace.samples.push(Sample {
            gpu_state,
            index: trace.samples.len(),
            begin,
            times,
            memory,
            gpu,
            errors,
            end,
        });
        let remaining = INTERVAL_MS.saturating_sub(start.elapsed().as_millis() as u32);
        if exited(&process, remaining.max(1))? {
            break;
        }
    }
    trace.exit_seen = anchor(origin);
    trace.final_times = times(&process)?;
    drop(query);
    trace.sampler_cpu_100ns = thread_cpu()?;
    Ok(trace)
}

fn summary(t: &Trace, launch: Anchor, discovery: Anchor, empty: Anchor) -> Result<Value> {
    let mut prev = t.setup_end;
    let mut cpu = Times::default();
    let final_cpu = t.final_times;
    let created = final_cpu.created_filetime_100ns;
    let exited = final_cpu.exited_filetime_100ns;
    ensure!(
        discovery.follows(&launch)
            && t.setup_begin.follows(&discovery)
            && t.setup_end.follows(&t.setup_begin)
            && created >= launch.filetime_100ns
            && created <= discovery.filetime_100ns
            && exited >= created
            && exited <= empty.filetime_100ns,
        "process clock boundaries"
    );
    let mut intervals = Vec::new();
    let mut busy = 0;
    let mut rates = 0;
    let mut active = 0;
    let mut warmups = Vec::new();
    let mut absent = Vec::new();
    let mut last_rate = None;
    let mut bad = Vec::new();
    for (i, s) in t.samples.iter().enumerate() {
        ensure!(
            s.index == i
                && s.begin.follows(&prev)
                && s.end.follows(&s.begin)
                && s.times.created_filetime_100ns == created
                && s.times.exited_filetime_100ns == 0
                && s.times.kernel_100ns >= cpu.kernel_100ns
                && s.times.user_100ns >= cpu.user_100ns,
            "sample {i} sequence, time or process mismatch"
        );
        prev = s.end;
        cpu = s.times;
        let previous = i.checked_sub(1).map(|n| &t.samples[n]);
        if let Some(p) = previous {
            let delta = s.begin.before_us - p.begin.before_us;
            ensure!(delta > 0, "duplicate sample time");
            intervals.push(delta);
        }
        busy += s.end.after_us - s.begin.before_us;
        match s.gpu_state {
            "warmup" => warmups.push(i),
            "rate" => {
                last_rate = Some(i);
                rates += 1;
                active += usize::from(s.gpu.as_ref().context("missing GPU")?.active());
            }
            "memory_only" | "no_instance" => absent.push(i),
            _ => bad.push(i),
        }
    }
    ensure!(
        t.exit_seen.follows(&prev)
            && empty.follows(&prev)
            && exited >= prev.filetime_100ns
            && final_cpu.user_100ns >= cpu.user_100ns
            && final_cpu.kernel_100ns >= cpu.kernel_100ns,
        "exit boundary or final CPU mismatch"
    );
    let first = t.samples.first().context("no live samples")?;
    intervals.sort_unstable();
    // Availability only describes a contiguous observed GPU instance lifetime.
    // Never certify whole-process or frame coverage from external samples.
    let available = bad.is_empty()
        && warmups.len() == 1
        && rates >= 2
        && active > 0
        && t.samples
            .iter()
            .all(|s| s.memory.is_some() && s.errors.is_empty());
    Ok(
        json!({"available":available,"count":t.samples.len(),"whole_process_coverage":false,
        "gpu_absent_indices":absent,"gpu_warmup_indices":warmups,
        "last_rate_to_exit_100ns":last_rate.map(|i|exited-t.samples[i].end.filetime_100ns),
        "gpu_invalid_indices":bad,"rate_samples":rates,"active_samples":active,
        "interval_min_us":intervals.first(),"interval_median_us":intervals.get(intervals.len()/2),
        "interval_max_us":intervals.last(),"over_two_intervals":intervals.iter().filter(|v|**v>u64::from(INTERVAL_MS)*2000).count(),
        "sampling_wall_us":busy,"creation_to_first_100ns":first.begin.filetime_100ns-created,
        "last_to_exit_100ns":exited-prev.filetime_100ns}),
    )
}

pub struct Monitor {
    origin: Instant,
    launch: Option<Anchor>,
    discovery: Option<Anchor>,
    job_empty: Option<Anchor>,
    pid: Option<u32>,
    receiver: Option<mpsc::Receiver<Result<Trace>>>,
    error: Option<String>,
}
impl Monitor {
    pub fn new() -> Self {
        Self {
            origin: Instant::now(),
            launch: None,
            discovery: None,
            job_empty: None,
            pid: None,
            receiver: None,
            error: None,
        }
    }
    pub fn launch(&mut self) {
        self.launch = Some(anchor(self.origin));
    }
    pub fn job_empty(&mut self) {
        self.job_empty = Some(anchor(self.origin));
    }
    pub fn discover(&mut self, pid: u32, process: &OwnedHandle, adapter: &str) {
        self.discovery = Some(anchor(self.origin));
        self.pid = Some(pid);
        let (tx, rx) = mpsc::sync_channel(1);
        let origin = self.origin;
        let adapter = adapter.to_owned();
        let spawned = process.try_clone().and_then(|p| {
            std::thread::Builder::new()
                .name("process-sampler".into())
                .spawn(move || {
                    let _ = tx.send(collect(origin, pid, p, &adapter));
                })
        });
        match spawned {
            Ok(_) => self.receiver = Some(rx),
            Err(e) => self.error = Some(e.to_string()),
        }
    }
    pub fn finish(self, report: &Value, p: &Package) -> Value {
        let mut result = json!({"version":1,"available":false,"launch_record":"launch.json",
            "mode":report["mode"],"desktop":report["desktop"],"adapter":report["adapter"],
            "fingerprint":p.fingerprint(),"geometry_sha256":p.manifest().geometry_sha256,
            "launcher_pid":report["pid"],"window_pid":self.pid,"window_exit":report["window_exit"],
            "launch":self.launch,"discovery":self.discovery,"job_empty":self.job_empty,
            "interval_ms":INTERVAL_MS,"paths":counters::PATHS});
        let status = (|| -> Result<()> {
            let rx = self
                .receiver
                .context(self.error.unwrap_or_else(|| "window not observed".into()))?;
            let trace = rx
                .recv_timeout(Duration::from_secs(3))
                .context("sampler timeout or disconnected")??;
            result["trace"] = json!(&trace);
            let s = summary(
                &trace,
                self.launch.context("no launch")?,
                self.discovery.context("no discovery")?,
                self.job_empty.context("job not drained")?,
            )?;
            result["summary"] = s;
            ensure!(
                report["window_pid"] == json!(self.pid)
                    && report["exit"] == 0
                    && report["window_exit"] == 0
                    && (report["mode"] == "window") == (report["pid"] == report["window_pid"]),
                "process binding or exit"
            );
            ensure!(
                result["summary"]["available"] == true,
                "missing, invalid or inactive counters"
            );
            Ok(())
        })();
        match status {
            Ok(()) => result["available"] = json!(true),
            Err(e) => result["error"] = json!(format!("{e:#}")),
        }
        result
    }
}
#[cfg(test)]
mod tests {
    use super::*;

    fn point(n: u64) -> Anchor {
        Anchor {
            before_us: n,
            after_us: n,
            filetime_100ns: n * 10,
        }
    }
    fn row(index: usize, n: u64) -> Sample {
        Sample {
            index,
            begin: point(n),
            end: point(n + 1),
            times: Times {
                created_filetime_100ns: 15,
                user_100ns: n,
                ..Times::default()
            },
            memory: None,
            gpu: None,
            gpu_state: "unavailable",
            errors: Vec::new(),
        }
    }
    #[test]
    fn missing_data_and_inconsistent_boundaries() {
        let mut t = Trace {
            setup_begin: point(3),
            setup_end: point(4),
            exit_seen: point(10),
            final_times: Times {
                created_filetime_100ns: 15,
                exited_filetime_100ns: 95,
                user_100ns: 8,
                ..Times::default()
            },
            ..Trace::default()
        };
        let check = |t: &Trace| summary(t, point(1), point(2), point(11));
        assert!(check(&t).is_err());
        t.samples = vec![row(0, 5), row(1, 8)];
        let s = check(&t).unwrap();
        assert_eq!(s["available"], false);
        assert_eq!(s["last_to_exit_100ns"], 5);
        assert_eq!(s["creation_to_first_100ns"], 35);
        assert_eq!(s["gpu_invalid_indices"], json!([0, 1]));
        for invalid in [row(0, 8), row(1, 5), row(1, 9)] {
            t.samples[1] = invalid;
            assert!(check(&t).is_err());
        }
        t.samples[1] = row(1, 8);
        t.samples[1].times.created_filetime_100ns += 1;
        assert!(check(&t).is_err());
        t.samples[1] = row(1, 8);
        t.samples[1].end.filetime_100ns = 79;
        assert!(check(&t).is_err());
        t.samples[1] = row(1, 8);
        t.final_times.user_100ns = 7;
        assert!(check(&t).is_err());
    }
}
