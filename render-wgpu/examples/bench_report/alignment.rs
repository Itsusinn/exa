//! Absolute times are integer UTC FILETIME ticks. No host and sampler
//! monotonic clocks are subtracted from each other.
use crate::comparison::records::number;
use anyhow::{ensure, Context, Result};
use serde::{Deserialize, Serialize};
use serde_json::{json, Value};

const UNIX_EPOCH: u64 = 116_444_736_000_000_000;
const PRECISE: u64 = 100; // 10 us audit budget per precise clock reading

#[derive(Clone, Copy, Deserialize, Serialize)]
pub struct Anchor {
    #[serde(rename = "before_us")]
    pub before: u64,
    #[serde(rename = "after_us")]
    pub after: u64,
    #[serde(rename = "filetime_100ns")]
    pub ft: u64,
}
impl Anchor {
    pub fn follows(self, p: Self) -> bool {
        self.before >= p.after && self.ft >= p.ft
    }
    fn offset(self) -> Result<i64> {
        ensure!(
            self.before <= self.after
                && self.after < i64::MAX as u64 / 20
                && (1..i64::MAX as u64 / 2).contains(&self.ft),
            "invalid clock bracket"
        );
        Ok(self.ft as i64 - self.before as i64 * 10)
    }
    pub fn guard(self) -> u64 {
        self.width() + PRECISE
    }
    fn width(self) -> u64 {
        (self.after - self.before) * 10
    }
}

// Intersect all possible UTC-minus-monotonic offsets. A long call cannot
// relax the consistency requirement between other, narrower brackets.
pub fn clock(anchors: &[Anchor], budget: u64) -> Result<Value> {
    let origin = anchors[0].offset()?;
    let mut min = i64::MAX;
    let mut max = i64::MIN;
    let mut lo = i64::MIN;
    let mut hi = i64::MAX;
    let mut width = 0;
    for &a in anchors {
        let offset = a.offset()?;
        let w = a.width();
        min = min.min(offset);
        max = max.max(offset);
        lo = lo.max(offset - w as i64 - budget as i64);
        hi = hi.min(offset + budget as i64);
        width = width.max(w);
    }
    ensure!(lo <= hi, "clock jump, incompatible UTC brackets");
    Ok(
        json!({"first_offset_100ns":origin,"drift_100ns":[min-origin,max-origin],
        "max_bracket_100ns":width,"common_offset_100ns":[lo,hi],"budget_100ns":budget}),
    )
}

pub fn sampler_clock(mut anchors: Vec<Anchor>) -> Result<Value> {
    let report = clock(&anchors, PRECISE)?;
    // Discovery and job_empty are concurrent with sampling. Overlapping
    // brackets have no prescribed ordering.
    anchors.sort_by_key(|a| (a.ft, a.before));
    let mut before = 0;
    for a in anchors {
        ensure!(before <= a.after, "sampler clock reversal");
        before = before.max(a.before);
    }
    Ok(report)
}

#[derive(Serialize)]
pub struct Stage {
    phase: &'static str,
    pass: Option<usize>,
    until: &'static str,
    anchor: Option<Anchor>,
    boundary_100ns: [u64; 2],
    pub safe_100ns: Option<[u64; 2]>,
}
impl Stage {
    pub fn touches(&self, [start, end]: [u64; 2]) -> bool {
        let [lo, hi] = self.boundary_100ns;
        start < hi && end > lo
    }
    pub fn contains(&self, [start, end]: [u64; 2]) -> bool {
        self.safe_100ns
            .is_some_and(|[lo, hi]| start >= lo && end <= hi)
    }
}
pub fn host(a: &Value) -> Result<Anchor> {
    let us = number(a, "unix_us")?;
    ensure!(us < 1 << 53, "host time precision");
    Ok(Anchor {
        before: number(a, "before_us")?,
        after: number(a, "after_us")?,
        ft: UNIX_EPOCH + 10 * us,
    })
}

pub fn stages(r: &Value, godot: bool, created: u64, exit: u64) -> Result<(Value, Vec<Stage>)> {
    let mut marks = Vec::new();
    let mut add = |phase, pass, record: &Value, key: &'static str| -> Result<()> {
        marks.push((phase, pass, key, host(&record[key])?));
        Ok(())
    };
    add("startup", None, r, "startup")?;
    add("pre_load", None, r, "load_begin")?;
    add("load", None, r, "load_end")?;
    add("initialize", None, r, "initialized")?;
    let mut previous = None;
    for (n, p) in r["passes"].as_array().context("passes")?.iter().enumerate() {
        add(
            if n == 0 { "pre_replay" } else { "after_reset" },
            previous,
            p,
            "begin",
        )?;
        previous = Some(n + 1);
        add("replay", previous, p, "end")?;
        add("close", previous, p, "closed")?;
        add("reset", previous, p, "reset")?;
    }
    if godot {
        add("after_reset", previous, r, "finished")?;
    } else {
        add("after_reset", previous, r, "drain_begin")?;
        add("drain", None, r, "finished")?;
        add("pre_write", None, r, "write_begin")?;
        add("write", None, r, "write_end")?;
    }
    add("cleanup", None, r, "cleaned")?;
    partition(marks, godot, created, exit)
}

pub type Mark = (&'static str, Option<usize>, &'static str, Anchor);

pub fn partition(
    marks: Vec<Mark>,
    godot: bool,
    created: u64,
    exit: u64,
) -> Result<(Value, Vec<Stage>)> {
    ensure!(!marks.is_empty(), "no clock marks");
    let anchors = marks.iter().map(|m| m.3).collect::<Vec<_>>();
    let budget = PRECISE + if godot { 10_000 } else { 0 };
    let report = clock(&anchors, budget)?;
    ensure!(
        anchors.windows(2).all(|a| a[1].follows(a[0])),
        "host clock reversal"
    );
    let mut stages = Vec::new();
    let mut start = created;
    for (phase, pass, until, a) in marks {
        ensure!(
            (created..=exit).contains(&a.ft),
            "host {until} outside process"
        );
        let guard = a.width() + budget;
        let end = a.ft.saturating_sub(guard);
        stages.push(Stage {
            phase,
            pass,
            until,
            anchor: Some(a),
            boundary_100ns: [end, a.ft + guard],
            safe_100ns: (start < end).then_some([start, end]),
        });
        start = a.ft + guard;
    }
    stages.push(Stage {
        phase: "shutdown",
        pass: None,
        until: "exit",
        anchor: None,
        boundary_100ns: [exit, exit],
        safe_100ns: (start < exit).then_some([start, exit]),
    });
    Ok((report, stages))
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn integer_epoch_and_clock_jump() {
        let a = host(&json!({"before_us":1,"after_us":2,"unix_us":1800000000000001u64})).unwrap();
        assert_eq!(a.ft, 134444736000000010);
        let mut b = Anchor {
            before: 101,
            after: 102,
            ft: a.ft + 1000,
        };
        assert!(clock(&[a, b], PRECISE).is_ok());
        b.ft += 50_000;
        assert!(clock(&[a, b], 10_100).is_err());
        b.ft = a.ft - 1;
        assert!(sampler_clock(vec![a, b]).is_err());
    }
    #[test]
    fn uncertain_and_straddling_windows_do_not_fit() {
        let s = Stage {
            phase: "load",
            pass: None,
            until: "load_end",
            anchor: None,
            boundary_100ns: [40, 42],
            safe_100ns: Some([20, 40]),
        };
        assert!(s.contains([20, 40]));
        assert!(!s.contains([19, 21]));
        assert!(!s.contains([30, 41]));
        assert!(!s.contains([19, 41]));
    }
}
