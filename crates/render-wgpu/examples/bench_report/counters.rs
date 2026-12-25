//! Reconstruct PDH transitions from the selected raw arrays, without Windows APIs.
use super::{Sample, PERIOD};
use anyhow::{ensure, Context, Result};
use serde::{Deserialize, Serialize};
use serde_json::Value;
use std::collections::{BTreeMap, BTreeSet};

pub const PATHS: [&str; 3] = [
    r"\GPU Process Memory(*)\Dedicated Usage",
    r"\GPU Process Memory(*)\Shared Usage",
    r"\GPU Engine(*)\Utilization Percentage",
];

#[derive(Deserialize)]
struct Raw {
    status: u32,
    multi: u32,
    first: i64,
    second: i64,
    filetime_100ns: u64,
    percent: Value,
}
type Counters = BTreeMap<String, Raw>;
#[derive(Deserialize)]
pub struct Gpu {
    collected_filetime_100ns: i64,
    dedicated_bytes: Counters,
    shared_bytes: Counters,
    engines: Counters,
}

#[derive(Serialize)]
pub struct Rate {
    pub busy_100ns: u64,
    pub elapsed_100ns: u64,
    pub percent: f64,
}
#[derive(Serialize)]
pub struct Observation {
    pub memory_bytes: BTreeMap<String, [u64; 2]>,
    pub rates: BTreeMap<String, Rate>,
    pub window_100ns: [u64; 2],
}

pub fn prefix(pid: u32, luid: &str) -> Result<String> {
    let (hi, lo) = luid.split_once('_').context("LUID")?;
    for word in [hi, lo] {
        ensure!(
            word.len() == 10
                && word.starts_with("0x")
                && word[2..].bytes().all(|c| c.is_ascii_hexdigit()),
            "LUID word"
        );
    }
    Ok(format!("pid_{pid}_luid_{luid}_phys_").to_ascii_lowercase())
}
fn index(s: &str) -> Result<u32> {
    let n = s.parse::<u32>()?;
    ensure!(n.to_string() == s, "noncanonical PDH index");
    Ok(n)
}

impl Gpu {
    fn arrays(&self) -> [&Counters; 3] {
        [&self.dedicated_bytes, &self.shared_bytes, &self.engines]
    }

    pub fn check(s: &Sample, prev: Option<&Sample>, prefix: &str) -> Result<Observation> {
        let g = &s.gpu;
        let last = prev.map(|p| &p.gpu);
        let stamp = u64::try_from(g.collected_filetime_100ns)?;
        ensure!(
            stamp > 0 && g.dedicated_bytes.keys().eq(g.shared_bytes.keys()),
            "PDH query or memory keys"
        );
        if let Some(p) = prev {
            // Local PDH time is useful only as a difference of two local stamps.
            let delta = g
                .collected_filetime_100ns
                .checked_sub(p.gpu.collected_filetime_100ns)
                .context("PDH time")?;
            ensure!(
                delta > 0 && (delta as u64).abs_diff(s.begin.ft - p.begin.ft) <= PERIOD,
                "PDH collection clock"
            );
        }
        for (i, array) in g.arrays().into_iter().enumerate() {
            if let Some(old) = last
                .map(|p| p.arrays()[i])
                .filter(|a| !a.is_empty() && !array.is_empty())
            {
                ensure!(old.keys().eq(array.keys()), "changed PDH instances");
            }
            for (name, r) in array {
                ensure!(
                    r.status <= 1
                        && r.first >= 0
                        && r.multi == 1
                        && r.filetime_100ns > 0
                        && r.filetime_100ns.abs_diff(stamp) <= PERIOD,
                    "invalid PDH {name}"
                );
                if let Some(old) = last.and_then(|p| p.arrays()[i].get(name)) {
                    ensure!(r.filetime_100ns > old.filetime_100ns, "stale PDH {name}");
                }
                if i != 2 {
                    ensure!(
                        r.second == 0 && r.percent.is_null(),
                        "invalid raw byte counter"
                    );
                }
            }
        }
        let mut obs = Observation {
            memory_bytes: BTreeMap::new(),
            rates: BTreeMap::new(),
            window_100ns: [s.begin.ft, s.end.ft],
        };
        let mut physical = BTreeSet::new();
        for (name, r) in &g.dedicated_bytes {
            let lower = name.to_ascii_lowercase();
            let phys = index(lower.strip_prefix(prefix).context("PID/LUID")?)?;
            ensure!(physical.insert(phys), "duplicate physical GPU");
            obs.memory_bytes.insert(
                name.clone(),
                [r.first as u64, g.shared_bytes[name].first as u64],
            );
        }
        let mut ids = BTreeSet::new();
        for (name, r) in &g.engines {
            let (mem, tail) = name.split_once("_eng_").context("physical GPU")?;
            let (id, kind) = tail.split_once("_engtype_").context("engine type")?;
            ensure!(
                g.dedicated_bytes.contains_key(mem)
                    && !kind.trim().is_empty()
                    && !kind.contains('#')
                    && ids.insert((mem, index(id)?)),
                "unknown or duplicate engine {name}"
            );
            let second = u64::try_from(r.second)?;
            ensure!(
                second > 0 && second.abs_diff(second.clamp(s.begin.ft, s.end.ft)) <= PERIOD,
                "engine UTC {name}"
            );
            obs.window_100ns[0] = obs.window_100ns[0].min(second);
            obs.window_100ns[1] = obs.window_100ns[1].max(second);
            if let Some(p) = last.and_then(|p| p.engines.get(name)) {
                ensure!(
                    r.first >= p.first && r.second > p.second,
                    "engine reset {name}"
                );
                let busy = (r.first - p.first) as u64;
                let elapsed = (r.second - p.second) as u64;
                let percent = 100. * busy as f64 / elapsed as f64;
                // serde_json without float_roundtrip may differ by a few ulps.
                ensure!(
                    r.percent.is_f64()
                        && r.percent
                            .as_f64()
                            .is_some_and(|v| v.to_bits().abs_diff(percent.to_bits()) <= 4),
                    "engine rate {name}"
                );
                obs.rates.insert(
                    name.clone(),
                    Rate {
                        busy_100ns: busy,
                        elapsed_100ns: elapsed,
                        percent,
                    },
                );
            } else {
                ensure!(r.percent.is_null(), "rate without previous engine");
            }
        }
        let state = if obs.memory_bytes.is_empty() {
            "no_instance"
        } else if g.engines.is_empty() {
            "memory_only"
        } else if obs.rates.is_empty() {
            "warmup"
        } else {
            "rate"
        };
        ensure!(state == s.gpu_state, "expected {state}");
        Ok(obs)
    }
}
