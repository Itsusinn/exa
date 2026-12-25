//! Per-process PDH wildcard arrays. Only selected instances leave the sampler.
use super::ticks;
use anyhow::{ensure, Context, Result};
use serde::Serialize;
use std::{
    collections::BTreeMap,
    mem::{size_of, size_of_val},
    ptr::{null, null_mut},
};
use windows_sys::{Wdk::Graphics::Direct3D::*, Win32::System::Performance::*};

pub const PATHS: [&str; 3] = [
    r"\GPU Process Memory(*)\Dedicated Usage",
    r"\GPU Process Memory(*)\Shared Usage",
    r"\GPU Engine(*)\Utilization Percentage",
];

// PDH uses the high DWORD first. Reject ambiguous identical adapter names.
fn adapter(expected: &str) -> Result<(String, Vec<i32>)> {
    let mut list = D3DKMT_ENUMADAPTERS::default();
    // SAFETY: fixed-size output list. Close every enumerated handle even on mismatch.
    let status = unsafe { D3DKMTEnumAdapters(&mut list) };
    ensure!(status == 0, "enum adapters {status:#x}");
    let mut matches = Vec::new();
    let mut errors = Vec::new();
    for a in list.Adapters.iter().take(list.NumAdapters as usize) {
        let mut info = D3DKMT_ADAPTERREGISTRYINFO::default();
        let mut query = D3DKMT_QUERYADAPTERINFO {
            hAdapter: a.hAdapter,
            Type: KMTQAITYPE_ADAPTERREGISTRYINFO,
            pPrivateDriverData: (&raw mut info).cast(),
            PrivateDriverDataSize: size_of_val(&info) as u32,
        };
        // SAFETY: query type matches the writable structure and live KMT handle.
        let status = unsafe {
            let s = D3DKMTQueryAdapterInfo(&mut query);
            D3DKMTCloseAdapter(&D3DKMT_CLOSEADAPTER {
                hAdapter: a.hAdapter,
            });
            s
        };
        if status != 0 {
            errors.push(status);
            continue;
        }
        let name = info
            .AdapterString
            .split(|v| *v == 0)
            .next()
            .unwrap_or_default();
        if name.iter().copied().eq(expected.encode_utf16()) {
            matches.push(format!(
                "0x{:08x}_0x{:08x}",
                a.AdapterLuid.HighPart as u32, a.AdapterLuid.LowPart
            ));
        }
    }
    ensure!(
        matches.len() == 1,
        "KMT name matches {}, query errors {errors:?}",
        matches.len()
    );
    // Some virtual adapters have no registry string. Keep those statuses
    // and require actual PID activity on the named adapter's exact LUID.
    Ok((matches.remove(0), errors))
}

fn selected(name: &str, prefix: &str, engine: bool) -> Result<bool> {
    if !name
        .get(..prefix.len())
        .is_some_and(|s| s.eq_ignore_ascii_case(prefix))
    {
        return Ok(false);
    }
    let rest = &name[prefix.len()..];
    let number = |s: &str| s.parse::<u32>().is_ok_and(|v| v.to_string() == s);
    if engine {
        let (phys, tail) = rest.split_once("_eng_").context("engine index")?;
        let (id, kind) = tail.split_once("_engtype_").context("engine type")?;
        ensure!(
            number(phys) && number(id) && !kind.is_empty() && !kind.contains('#'),
            "invalid engine instance"
        );
    } else {
        ensure!(number(rest), "invalid physical index");
    }
    Ok(true)
}

#[derive(Serialize, Clone, Copy, Default)]
pub struct Raw {
    status: u32,
    filetime_100ns: u64,
    first: i64,
    second: i64,
    multi: u32,
    percent: Option<f64>,
}
impl Raw {
    fn valid(&self) -> bool {
        matches!(self.status, PDH_CSTATUS_NEW_DATA | PDH_CSTATUS_VALID_DATA)
            && self.first >= 0
            && self.filetime_100ns > 0
    }
    // PERF_100NSEC_TIMER. Never bridge a missing observation or counter reset.
    fn rate(self, prev: Self) -> Option<f64> {
        if !self.valid()
            || !prev.valid()
            || self.filetime_100ns <= prev.filetime_100ns
            || prev.second <= 0
            || self.second <= prev.second
            || self.first < prev.first
        {
            return None;
        }
        let elapsed = self.second - prev.second;
        let busy = self.first - prev.first;
        Some(100. * busy as f64 / elapsed as f64)
    }
}
type Values = BTreeMap<String, Raw>;

#[derive(Serialize, Default)]
pub struct Gpu {
    collected_filetime_100ns: i64,
    dedicated_bytes: Values,
    shared_bytes: Values,
    engines: Values,
}

impl Gpu {
    pub fn classify(&mut self, previous: Option<&Self>, begin: u64, end: u64) -> &'static str {
        for (name, r) in &mut self.engines {
            r.percent = previous
                .and_then(|p| p.engines.get(name))
                .and_then(|prev| r.rate(*prev));
        }
        let state = self.state(previous, begin, end);
        if state != "rate" {
            for r in self.engines.values_mut() {
                r.percent = None;
            }
        }
        state
    }
    pub fn has_memory(&self) -> bool {
        !self.dedicated_bytes.is_empty()
    }
    fn state(&self, previous: Option<&Self>, begin: u64, end: u64) -> &'static str {
        // PDH TimeStamp is local. The timer denominator is UTC, with coarser
        // precision than the outer anchors. Allow one polling period of skew.
        let slack = u64::from(super::INTERVAL_MS) * 10_000;
        if self.collected_filetime_100ns <= 0
            || previous.is_some_and(|p| self.collected_filetime_100ns <= p.collected_filetime_100ns)
            || !self.dedicated_bytes.keys().eq(self.shared_bytes.keys())
            || [
                (&self.dedicated_bytes, previous.map(|p| &p.dedicated_bytes)),
                (&self.shared_bytes, previous.map(|p| &p.shared_bytes)),
                (&self.engines, previous.map(|p| &p.engines)),
            ]
            .into_iter()
            .any(|(current, old)| {
                current.iter().any(|(name, r)| {
                    !r.valid()
                        || r.filetime_100ns
                            .abs_diff(self.collected_filetime_100ns as u64)
                            > slack
                        || old
                            .and_then(|o| o.get(name))
                            .is_some_and(|o| o.filetime_100ns >= r.filetime_100ns)
                })
            })
            || self.engines.iter().any(|(name, r)| {
                r.second <= 0
                    || !(begin.saturating_sub(slack)..=end.saturating_add(slack))
                        .contains(&(r.second as u64))
                    || !name
                        .split_once("_eng_")
                        .is_some_and(|(mem, _)| self.dedicated_bytes.contains_key(mem))
            })
        {
            return "invalid";
        }
        if previous.is_some_and(|p| {
            p.has_memory()
                && self.has_memory()
                && !self.dedicated_bytes.keys().eq(p.dedicated_bytes.keys())
        }) {
            return "discontinuity";
        }
        if self.engines.is_empty() {
            return if self.dedicated_bytes.is_empty() {
                "no_instance"
            } else {
                "memory_only"
            };
        }
        if let Some(p) = previous.filter(|p| !p.engines.is_empty()) {
            if !self.engines.keys().eq(p.engines.keys())
                || self.engines.values().any(|r| r.percent.is_none())
            {
                return "discontinuity";
            }
            "rate"
        } else {
            "warmup"
        }
    }
    pub fn active(&self) -> bool {
        self.engines
            .values()
            .any(|r| r.percent.is_some_and(|v| v > 0.))
    }
}

pub struct Query {
    handle: PDH_HQUERY,
    counters: [PDH_HCOUNTER; 3],
    pub luid: String,
    pub unnamed_status: Vec<i32>,
}
impl Drop for Query {
    fn drop(&mut self) {
        // SAFETY: owns the query and all associated counters.
        unsafe {
            PdhCloseQuery(self.handle);
        }
    }
}
impl Query {
    pub fn new(expected: &str) -> Result<Self> {
        let (luid, unnamed_status) = adapter(expected)?;
        let mut handle = null_mut();
        // SAFETY: real-time local query, NUL terminated paths, writable out handles.
        unsafe {
            let s = PdhOpenQueryW(null(), 0, &mut handle);
            ensure!(s == 0, "open PDH {s:#x}");
            let mut q = Self {
                handle,
                counters: [null_mut(); 3],
                luid,
                unnamed_status,
            };
            for (i, path) in PATHS.iter().enumerate() {
                let wide = path.encode_utf16().chain([0]).collect::<Vec<_>>();
                let s = PdhAddEnglishCounterW(handle, wide.as_ptr(), 0, &mut q.counters[i]);
                ensure!(s == 0, "add {path} {s:#x}");
                let mut info = [0u64; 512];
                let mut bytes = size_of_val(&info) as u32;
                let p = info.as_mut_ptr().cast::<PDH_COUNTER_INFO_W>();
                let s = PdhGetCounterInfoW(q.counters[i], false, &mut bytes, p);
                ensure!(s == 0, "counter info {path} {s:#x}");
                let kind = (*p).dwType;
                // winperf.h PERF_COUNTER_LARGE_RAWCOUNT and PERF_100NSEC_TIMER
                ensure!(
                    kind == if i == 2 { 0x20510500 } else { 0x10100 },
                    "{path} unexpected type {kind:#x}"
                );
            }
            // Force the first collection before spawn. No PID is bound yet.
            q.collect()?;
            Ok(q)
        }
    }
    fn collect(&self) -> Result<i64> {
        let mut stamp = 0;
        // SAFETY: sampler exclusively owns this open query.
        let s = unsafe { PdhCollectQueryDataWithTime(self.handle, &mut stamp) };
        ensure!(s == 0 && stamp > 0, "PDH collect {s:#x}");
        Ok(stamp)
    }
    pub fn read(&self, pid: u32) -> Result<Gpu> {
        let prefix = format!("pid_{pid}_luid_{}_phys_", self.luid);
        Ok(Gpu {
            collected_filetime_100ns: self.collect()?,
            dedicated_bytes: self.array(0, &prefix)?,
            shared_bytes: self.array(1, &prefix)?,
            engines: self.array(2, &prefix)?,
        })
    }
    fn array(&self, i: usize, prefix: &str) -> Result<Values> {
        let counter = self.counters[i];
        let mut bytes = 0;
        let mut count = 0;
        // SAFETY: size probe followed by a bounded aligned allocation. PDH stores
        // both the array and NUL-terminated instance names in this buffer.
        let s = unsafe { PdhGetRawCounterArrayW(counter, &mut bytes, &mut count, null_mut()) };
        ensure!(
            s == PDH_MORE_DATA && bytes <= 16 * 1024 * 1024,
            "PDH size {} {s:#x}",
            PATHS[i]
        );
        let mut buf = vec![0u64; (bytes as usize).div_ceil(8)];
        let ptr = buf.as_mut_ptr().cast::<PDH_RAW_COUNTER_ITEM_W>();
        // SAFETY: advertised byte count fits, count checked before slicing.
        let s = unsafe { PdhGetRawCounterArrayW(counter, &mut bytes, &mut count, ptr) };
        let len = size_of_val(buf.as_slice());
        ensure!(
            s == 0 && count as usize <= len / size_of::<PDH_RAW_COUNTER_ITEM_W>(),
            "PDH array {} {s:#x}",
            PATHS[i]
        );
        let mut values = Values::new();
        // SAFETY: successful PDH call initialized count entries, storage stays live.
        for item in unsafe { std::slice::from_raw_parts(ptr, count as usize) } {
            let offset = (item.szName as usize).wrapping_sub(ptr as usize);
            ensure!(offset < len && offset.is_multiple_of(2), "PDH name bounds");
            // SAFETY: aligned and bounded by the remaining initialized allocation.
            let tail = unsafe { std::slice::from_raw_parts(item.szName, (len - offset) / 2) };
            if tail.len() < prefix.len()
                || !tail
                    .iter()
                    .zip(prefix.bytes())
                    .all(|(&x, b)| x <= 127 && (x as u8).eq_ignore_ascii_case(&b))
            {
                continue;
            }
            let end = tail
                .iter()
                .position(|v| *v == 0)
                .context("unterminated PDH name")?;
            let name = String::from_utf16(&tail[..end])?;
            if selected(&name, prefix, i == 2)? {
                let r = item.RawValue;
                let value = Raw {
                    status: r.CStatus,
                    filetime_100ns: ticks(r.TimeStamp),
                    first: r.FirstValue,
                    second: r.SecondValue,
                    multi: r.MultiCount,
                    percent: None,
                };
                ensure!(
                    values.insert(name, value).is_none(),
                    "duplicate GPU instance"
                );
            }
        }
        Ok(values)
    }
}
#[cfg(test)]
impl Gpu {
    pub(super) fn fixture(timestamp: i64, busy: Option<i64>) -> Self {
        let mut gpu = Self {
            collected_filetime_100ns: timestamp,
            ..Self::default()
        };
        if let Some(first) = busy {
            let r = Raw {
                filetime_100ns: timestamp as u64,
                first,
                second: timestamp,
                ..Default::default()
            };
            let name = "pid_12_luid_0x00000000_0xabc01234_phys_0";
            gpu.dedicated_bytes.insert(name.into(), r);
            gpu.shared_bytes.insert(name.into(), r);
            gpu.engines.insert(format!("{name}_eng_0_engtype_3D"), r);
        }
        gpu
    }
}
#[cfg(test)]
mod tests {
    use super::*;

    const PREFIX: &str = "pid_12_luid_0x00000000_0xabc01234_phys_";
    #[test]
    fn exact_pid_luid_and_physical_engine() {
        let name = format!("{PREFIX}0_eng_2_engtype_Compute 1");
        assert!(selected(&name.replace("abc", "ABC"), PREFIX, true).unwrap());
        assert!(selected(&format!("{PREFIX}1"), PREFIX, false).unwrap());
        for other in [
            name.replace("pid_12", "pid_123"),
            name.replace("abc", "abd"),
            name.replace("00000000", "00000001"),
        ] {
            assert!(!selected(&other, PREFIX, true).unwrap());
        }
        for bad in [
            format!("{name}#1"),
            name.replace("_2_", "_-2_"),
            name.replace("_0_eng_", "_00_eng_"),
        ] {
            assert!(selected(&bad, PREFIX, true).is_err());
        }
        assert!(selected(&name, PREFIX, false).is_err());
    }

    fn snapshot(timestamp: i64, busy: i64) -> Gpu {
        Gpu::fixture(timestamp, Some(busy))
    }
    #[test]
    fn only_adjacent_live_observations_give_rates() {
        let mut first = snapshot(10, 1);
        let mut next = snapshot(20, 3);
        let mut missing = Gpu {
            collected_filetime_100ns: 30,
            ..Gpu::default()
        };
        let mut resumed = snapshot(40, 9);
        let mut reset = snapshot(50, 1);
        let rate = |g: &Gpu| g.engines.values().next().unwrap().percent;
        // Query preflight does not supply a previous process snapshot.
        assert_eq!(first.classify(None, 10, 11), "warmup");
        assert_eq!(rate(&first), None);
        assert_eq!(next.classify(Some(&first), 20, 21), "rate");
        assert_eq!(rate(&next), Some(20.));
        assert_eq!(missing.classify(Some(&next), 30, 31), "no_instance");
        assert_eq!(resumed.classify(Some(&missing), 40, 41), "warmup");
        assert_eq!(rate(&resumed), None);
        assert_eq!(reset.classify(Some(&resumed), 50, 51), "discontinuity");
        assert_eq!(rate(&reset), None);
        // Even an otherwise calculable delta is unusable on a bad clock.
        next.collected_filetime_100ns = 9;
        assert_eq!(next.classify(Some(&first), 20, 21), "invalid");
        assert_eq!(rate(&next), None);
    }

    #[test]
    fn stale_invalid_reset_and_uncapped_rates() {
        let initial = snapshot(10, 1);
        let mut now = snapshot(20, 6);
        let prev = *initial.engines.values().next().unwrap();
        let r = now.engines.values_mut().next().unwrap();
        assert_eq!(r.rate(prev), Some(50.));
        assert_eq!(r.rate(*r), None);
        assert_eq!(Raw { first: 0, ..*r }.rate(prev), None);
        assert_eq!(
            Raw {
                status: PDH_CSTATUS_NO_INSTANCE,
                ..*r
            }
            .rate(prev),
            None
        );
        assert_eq!(Raw { first: 14, ..*r }.rate(prev), Some(130.));
        r.percent = r.rate(prev);
        assert_eq!(initial.state(None, 10, 11), "warmup");
        assert_eq!(now.state(Some(&initial), 20, 21), "rate");
        assert_eq!(now.state(Some(&now), 20, 21), "invalid");
        assert_eq!(now.state(None, 2_000_000, 2_000_001), "invalid");
        now.engines.clear();
        assert_eq!(now.state(Some(&initial), 20, 21), "memory_only");
        now.shared_bytes.clear();
        assert_eq!(now.state(None, 20, 21), "invalid");
        now.dedicated_bytes.clear();
        assert_eq!(now.state(None, 20, 21), "no_instance");
    }
}
