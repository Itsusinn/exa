//! D1a2: warm up on the sampler thread before launching the replay.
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
const MAX_INTERVAL_US: u64 = INTERVAL_MS as u64 * 2000;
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
        prev.after_us >= prev.before_us
            && self.before_us >= prev.after_us
            && self.after_us >= self.before_us
            && self.filetime_100ns >= prev.filetime_100ns
            && self.compatible(prev)
    }

    // Concurrent events (notably discovery and samples) may overlap. Bound
    // wall-clock motion by the monotonic brackets plus one polling period.
    fn compatible(&self, other: &Self) -> bool {
        let dt = i128::from(self.filetime_100ns) - i128::from(other.filetime_100ns);
        let slack = i128::from(INTERVAL_MS) * 10_000;
        let low = (i128::from(self.before_us) - i128::from(other.after_us)) * 10;
        let high = (i128::from(self.after_us) - i128::from(other.before_us)) * 10;
        (low - slack..=high + slack).contains(&dt)
            && (low <= 0 || dt >= 0)
            && (high >= 0 || dt <= 0)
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
#[derive(Serialize, Default)]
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
fn classify(previous: Option<&Sample>, gpu: &mut Gpu, begin: Anchor, end: Anchor) -> &'static str {
    if previous.is_some_and(|p| begin.before_us.saturating_sub(p.begin.before_us) > MAX_INTERVAL_US)
    {
        return "discontinuity";
    }
    let last = previous
        .filter(|p| {
            matches!(
                p.gpu_state,
                "warmup" | "rate" | "no_instance" | "memory_only"
            )
        })
        .and_then(|p| p.gpu.as_ref());
    gpu.classify(last, begin.filetime_100ns, end.filetime_100ns)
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
    setup_cpu_100ns: u64,
    sampler_cpu_100ns: u64,
}
fn collect(
    origin: Instant,
    adapter: &str,
    ready: mpsc::SyncSender<()>,
    target: mpsc::Receiver<(u32, OwnedHandle)>,
) -> Result<Trace> {
    let mut trace = Trace {
        setup_begin: anchor(origin),
        ..Trace::default()
    };
    let query = match Query::new(adapter) {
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
    trace.setup_cpu_100ns = thread_cpu()?;
    trace.setup_end = anchor(origin);
    ready.send(())?;
    let (pid, process) = target.recv().context("no verified early process")?;
    while !exited(&process, 0)? {
        let start = Instant::now();
        let begin = anchor(origin);
        let times = times(&process)?;
        let mut errors = Vec::new();
        let memory = memory(&process)
            .map_err(|e| errors.push(format!("{e:#}")))
            .ok();
        let mut gpu = query
            .as_ref()
            .and_then(|q| q.read(pid).map_err(|e| errors.push(format!("{e:#}"))).ok());
        let end = anchor(origin);
        if exited(&process, 0)? || times.exited_filetime_100ns != 0 {
            trace.discarded_exit_overlap = Some([begin, end]);
            break;
        }
        let gpu_state = gpu.as_mut().map_or("unavailable", |g| {
            classify(trace.samples.last(), g, begin, end)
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

fn summary(
    t: &Trace,
    launch: Anchor,
    bound: Anchor,
    discovery: Anchor,
    empty: Anchor,
) -> Result<Value> {
    let mut prev = bound;
    let mut cpu = Times::default();
    let final_cpu = t.final_times;
    let created = final_cpu.created_filetime_100ns;
    let exited = final_cpu.exited_filetime_100ns;
    ensure!(
        t.setup_end.follows(&t.setup_begin)
            && launch.follows(&t.setup_end)
            && bound.follows(&launch)
            && discovery.follows(&bound)
            && empty.follows(&discovery)
            && created >= launch.filetime_100ns
            && created <= bound.filetime_100ns
            && exited >= discovery.filetime_100ns
            && t.exit_seen.compatible(&discovery)
            && exited <= t.exit_seen.filetime_100ns
            && exited <= empty.filetime_100ns
            && t.sampler_cpu_100ns >= t.setup_cpu_100ns,
        "process clock boundaries"
    );
    let mut intervals = Vec::new();
    let mut busy = 0;
    let mut rates = 0;
    let mut active = 0;
    let mut warmups = Vec::new();
    let mut absent = Vec::new();
    let mut first_memory = None;
    let mut last_memory = None;
    let mut first_active = None;
    let mut first_rate = None;
    let mut last_rate = None;
    let mut bad = Vec::new();
    for (i, s) in t.samples.iter().enumerate() {
        ensure!(
            s.index == i
                && s.begin.follows(&prev)
                && s.end.follows(&s.begin)
                && s.begin.compatible(&launch)
                && s.begin.compatible(&discovery)
                && s.end.compatible(&discovery)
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
        if s.gpu.as_ref().is_some_and(Gpu::has_memory) {
            first_memory.get_or_insert(i);
            last_memory = Some(i);
        }
        match s.gpu_state {
            "warmup" => warmups.push(i),
            "rate" => {
                first_rate.get_or_insert(i);
                last_rate = Some(i);
                rates += 1;
                if s.gpu.as_ref().context("missing GPU")?.active() {
                    first_active.get_or_insert(i);
                    active += 1;
                }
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
    if let Some([begin, end]) = t.discarded_exit_overlap {
        ensure!(
            begin.follows(&prev) && end.follows(&begin) && t.exit_seen.follows(&end),
            "discard clock boundaries"
        );
    }
    let pre_window = t
        .samples
        .iter()
        .take_while(|s| s.end.after_us < discovery.before_us)
        .count();
    intervals.sort_unstable();
    // Availability only describes a contiguous observed GPU instance lifetime.
    // Never certify whole-process or frame coverage from external samples.
    let continuous_memory = first_memory.zip(last_memory).is_some_and(|(first, last)| {
        t.samples[first..=last]
            .iter()
            .all(|s| s.gpu.as_ref().is_some_and(Gpu::has_memory))
    });
    let gaps = intervals.iter().filter(|v| **v > MAX_INTERVAL_US).count();
    let available = bad.is_empty()
        && gaps == 0
        && pre_window > 0
        && continuous_memory
        && t.setup_error.is_none()
        && warmups.len() == 1
        && rates >= 2
        && active > 0
        && t.samples
            .iter()
            .all(|s| s.memory.is_some() && s.errors.is_empty());
    Ok(
        json!({"available":available,"count":t.samples.len(),"whole_process_coverage":false,
        "creation_to_window_100ns":discovery.filetime_100ns-created,
        "pre_window_samples":pre_window,"gpu_memory_contiguous":continuous_memory,
        "first_memory_index":first_memory,"last_memory_index":last_memory,
        "first_rate_index":first_rate,"last_rate_index":last_rate,"first_active_index":first_active,
        "gpu_absent_indices":absent,"gpu_warmup_indices":warmups,
        "last_rate_to_exit_100ns":last_rate.map(|i|exited-t.samples[i].end.filetime_100ns),
        "gpu_invalid_indices":bad,"rate_samples":rates,"active_samples":active,
        "interval_min_us":intervals.first(),"interval_median_us":intervals.get(intervals.len()/2),
        "interval_max_us":intervals.last(),"over_two_intervals":gaps,
        "sampling_wall_us":busy,"creation_to_first_100ns":first.begin.filetime_100ns-created,
        "last_to_exit_100ns":exited-prev.filetime_100ns}),
    )
}

#[derive(Serialize, Clone, Copy, PartialEq, Eq, Debug)]
struct Identity {
    pid: u32,
    created_filetime_100ns: u64,
}
impl Identity {
    fn read(handle: &OwnedHandle) -> Result<Self> {
        // SAFETY: retained process handle with query rights.
        let pid = unsafe { GetProcessId(handle.as_raw_handle()) };
        ensure!(pid != 0, "process ID unavailable");
        Ok(Self {
            pid,
            created_filetime_100ns: times(handle)?.created_filetime_100ns,
        })
    }
}

fn verify_binding(
    early: Identity,
    window: Identity,
    final_times: Times,
    report: &Value,
) -> Result<()> {
    ensure!(
        early == window
            && early.created_filetime_100ns == final_times.created_filetime_100ns
            && report["window_pid"] == early.pid
            && report["exit"] == 0
            && report["window_exit"] == 0
            && report["host"] == "wgpu"
            && report["pid"] == report["window_pid"],
        "process binding or exit"
    );
    Ok(())
}

pub struct Monitor {
    origin: Instant,
    launch: Option<Anchor>,
    bound: Option<Anchor>,
    discovery: Option<Anchor>,
    job_empty: Option<Anchor>,
    image: Option<String>,
    early: Option<Identity>,
    window: Option<Identity>,
    sender: Option<mpsc::SyncSender<(u32, OwnedHandle)>>,
    receiver: mpsc::Receiver<Result<Trace>>,
    error: Option<String>,
}
impl Monitor {
    pub fn new(adapter: &str) -> Self {
        let origin = Instant::now();
        let adapter = adapter.to_owned();
        let (tx, receiver) = mpsc::sync_channel(1);
        let (sender, target) = mpsc::sync_channel(1);
        let (ready, initialized) = mpsc::sync_channel(1);
        let setup = std::thread::Builder::new()
            .name("process-sampler".into())
            .spawn(move || {
                let _ = tx.send(collect(origin, &adapter, ready, target));
            })
            .context("start sampler")
            .and_then(|_| {
                initialized
                    .recv_timeout(Duration::from_secs(10))
                    .context("sampler setup timeout or disconnected")
            });
        Self {
            origin,
            launch: None,
            bound: None,
            discovery: None,
            job_empty: None,
            early: None,
            window: None,
            image: None,
            receiver,
            sender: setup.is_ok().then_some(sender),
            error: setup.err().map(|e| format!("{e:#}")),
        }
    }
    pub fn launch(&mut self) {
        self.launch = Some(anchor(self.origin));
    }
    pub fn job_empty(&mut self) {
        self.job_empty = Some(anchor(self.origin));
    }
    pub fn pending(&self) -> bool {
        self.sender.is_some()
    }
    pub fn fail(&mut self, e: anyhow::Error) {
        self.error.get_or_insert_with(|| format!("{e:#}"));
        self.sender = None;
    }
    pub fn bind(&mut self, process: &OwnedHandle, image: &str) {
        let Some(tx) = self.sender.take() else { return };
        let status = (|| -> Result<()> {
            let id = Identity::read(process)?;
            let handle = process.try_clone()?;
            self.image = Some(image.to_owned());
            self.early = Some(id);
            self.bound = Some(anchor(self.origin));
            tx.send((id.pid, handle))?;
            Ok(())
        })();
        if let Err(e) = status {
            self.fail(e);
        }
    }
    pub fn discover(&mut self, pid: u32, process: &OwnedHandle) {
        self.discovery = Some(anchor(self.origin));
        match Identity::read(process) {
            Ok(id) if id.pid == pid => self.window = Some(id),
            Ok(_) => self.fail(anyhow::anyhow!("window PID changed")),
            Err(e) => self.fail(e),
        }
        if self.pending() {
            self.fail(anyhow::anyhow!("no early binding before visible window"));
        }
    }
    pub fn finish(self, report: &Value, p: &Package) -> Value {
        let mut result = json!({"version":2,"available":false,"launch_record":"launch.json",
            "mode":report["mode"],"desktop":report["desktop"],"adapter":report["adapter"],
            "fingerprint":p.fingerprint(),"geometry_sha256":p.manifest().geometry_sha256,
            "launcher_pid":report["pid"],"window_pid":report["window_pid"],"window_exit":report["window_exit"],
            "early_process":self.early,"image":self.image,"window_process":self.window,"bound":self.bound,
            "launch":self.launch,"discovery":self.discovery,"job_empty":self.job_empty,
            "interval_ms":INTERVAL_MS,"paths":counters::PATHS});
        if let Some(layout) = report.get("terrain_layout") {
            result["terrain_layout"] = layout.clone();
        }
        if let Some(profile) = report.get("profile") {
            result["profile"] = profile.clone();
        }
        if let Some(version) = report.get("benchmark") {
            result["benchmark"] = version.clone();
        }
        let status = (|| -> Result<()> {
            drop(self.sender);
            if let Some(error) = self.error {
                anyhow::bail!("{error}");
            }
            let trace = self
                .receiver
                .recv_timeout(Duration::from_secs(3))
                .context("sampler timeout or disconnected")??;
            result["trace"] = json!(&trace);
            verify_binding(
                self.early.context("no early binding")?,
                self.window.context("no window process")?,
                trace.final_times,
                report,
            )?;
            let s = summary(
                &trace,
                self.launch.context("no launch")?,
                self.bound.context("no binding")?,
                self.discovery.context("no discovery")?,
                self.job_empty.context("job not drained")?,
            )?;
            result["summary"] = s;
            ensure!(
                result["summary"]["available"] == true,
                "missing pre-window sample, interrupted, invalid or inactive counters"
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
    fn same_window_process_required() {
        let mut report = json!({"pid":2,"window_pid":2,"host":"wgpu","exit":0,"window_exit":0});
        let engine = Identity {
            pid: 2,
            created_filetime_100ns: 15,
        };
        let wrapper = Identity { pid: 1, ..engine };
        let reused = Identity {
            created_filetime_100ns: 16,
            ..engine
        };
        let times = row(0, 5).times;
        assert!(verify_binding(engine, engine, times, &report).is_ok());
        assert!(verify_binding(wrapper, engine, times, &report).is_err());
        assert!(verify_binding(engine, reused, times, &report).is_err());
        assert!(verify_binding(reused, reused, times, &report).is_err());
        report["window_pid"] = json!(1);
        assert!(verify_binding(wrapper, wrapper, times, &report).is_err());
        report["pid"] = json!(1);
        assert!(verify_binding(wrapper, wrapper, times, &report).is_ok());
        report["window_exit"] = json!(1);
        assert!(verify_binding(wrapper, wrapper, times, &report).is_err());
    }

    #[test]
    fn absent_edges_are_partial_and_internal_gaps_fail() {
        let make = |missing: &[usize]| {
            let mut t = Trace {
                setup_begin: point(0),
                setup_end: point(1),
                exit_seen: point(24),
                final_times: Times {
                    created_filetime_100ns: 15,
                    exited_filetime_100ns: 230,
                    user_100ns: 22,
                    ..Times::default()
                },
                ..Trace::default()
            };
            for i in 0..9 {
                let mut sample = row(i, 4 + i as u64 * 2);
                sample.memory = Some(Memory::default());
                let mut gpu = Gpu::fixture(
                    sample.begin.filetime_100ns as i64,
                    (!missing.contains(&i)).then_some(i as i64),
                );
                sample.gpu_state = classify(t.samples.last(), &mut gpu, sample.begin, sample.end);
                sample.gpu = Some(gpu);
                t.samples.push(sample);
            }
            t
        };
        let check = |t: &Trace| summary(t, point(1), point(2), point(9), point(25)).unwrap();
        let mut trace = make(&[0, 1, 8]);
        let s = check(&trace);
        assert_eq!(s["available"], true);
        assert_eq!(s["whole_process_coverage"], false);
        assert_eq!(s["gpu_absent_indices"], json!([0, 1, 8]));
        assert_eq!(s["gpu_warmup_indices"], json!([2]));
        assert_eq!(s["first_rate_index"], 3);
        assert_eq!(s["last_rate_index"], 7);
        assert_eq!(s["pre_window_samples"], 2);
        assert_eq!(check(&make(&[0, 4, 8]))["available"], false);
        assert_eq!(
            check(&make(&(0..9).collect::<Vec<_>>()))["available"],
            false
        );
        assert_eq!(
            summary(&trace, point(1), point(2), point(3), point(25)).unwrap()["available"],
            false
        );
        trace.samples[0].memory = None;
        assert_eq!(check(&trace)["available"], false);
        let mut late = Gpu::fixture(2_000_000, Some(100));
        assert_eq!(
            classify(
                trace.samples.last(),
                &mut late,
                point(200_000),
                point(200_001)
            ),
            "discontinuity"
        );
    }

    #[test]
    fn missing_data_and_inconsistent_boundaries() {
        let mut t = Trace {
            setup_begin: point(0),
            setup_end: point(1),
            exit_seen: point(10),
            final_times: Times {
                created_filetime_100ns: 15,
                exited_filetime_100ns: 95,
                user_100ns: 8,
                ..Times::default()
            },
            ..Trace::default()
        };
        let check = |t: &Trace| summary(t, point(1), point(2), point(7), point(11));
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
        t.setup_end = point(2);
        assert!(check(&t).is_err());
        t.setup_end = point(1);
        t.exit_seen.filetime_100ns += 1_000_000;
        assert!(check(&t).is_err());
        t.exit_seen = point(10);
        t.final_times.user_100ns = 7;
        assert!(check(&t).is_err());
    }
}
