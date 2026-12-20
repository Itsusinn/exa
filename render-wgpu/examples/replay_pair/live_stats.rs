//! Frame numbering is one-based. Event bands use (left.frame, right.frame].
//! Host and sampler clocks meet only through UTC brackets.
use super::*;
use resources::alignment::{self, Anchor, Mark};

const COSTS: [&str; 11] = [
    "upload_us",
    "dirty_us",
    "geometry_us",
    "mesh_us",
    "select_us",
    "nodes_us",
    "equipment_us",
    "sync_us",
    "far_us",
    "far_inner_us",
    "updates",
];
const LEVELS: [&str; 13] = [
    "loaded",
    "uploaded",
    "pending",
    "roots",
    "columns",
    "fallback",
    "expired",
    "discarded",
    "stale",
    "queued",
    "in_flight",
    "todo",
    "far_uploads",
];
const OBS: [&str; 5] = [
    "observe_us",
    "prev_write_us",
    "probe_cost_us",
    "calls",
    "primitives",
];

fn distribution(mut pairs: Vec<(u64, u64)>) -> Value {
    if pairs.is_empty() {
        return Value::Null;
    }
    let total = pairs.iter().map(|x| x.0 as u128).sum::<u128>();
    pairs.sort_unstable();
    let n = pairs.len();
    let rank = |p: usize| pairs[(p * n).div_ceil(100) - 1].0;
    let (max, frame) = pairs[n - 1];
    json!({"n":n,"sum":total,"min":pairs[0].0,"p50":rank(50),"p95":rank(95),"p99":rank(99),"max":max,"max_frame":frame})
}

fn check(rows: &[Value]) -> Result<()> {
    let mut last = 0;
    for row in rows {
        let pre = number(row, "pre_us")?;
        let post = number(row, "post_us")?;
        for k in COSTS.into_iter().chain(LEVELS).chain(OBS) {
            ensure!(number(row, k)? < (1 << 48), "invalid {k}");
        }
        ensure!(
            post > pre
                && pre > last
                && post < (1 << 48)
                && number(row, "observe_us")? <= post - pre
                && number(row, "prev_write_us")? + number(row, "probe_cost_us")? <= pre - last
                && row["ready"].is_boolean()
                && row["gi"].is_boolean()
                && number(row, "roots")? <= 81
                && number(row, "columns")? <= 82944
                && row["phase"].is_string(),
            "frame timing or state {}",
            row["frame"]
        );
        if row["ready"] == true {
            ensure!(
                row["jobs"].as_array().context("jobs")?.iter().all(|j| j
                    .as_array()
                    .is_some_and(|a| a.iter().all(|v| v.as_u64().is_some_and(|us| us <= pre)))),
                "job exceeds clock"
            );
        }
        last = post;
    }
    Ok(())
}

// The caller first validates all counters, timestamps and job triples.
fn n(row: &Value, key: &str) -> u64 {
    row[key].as_u64().unwrap()
}

fn spike(a: &Value, b: &Value) -> Value {
    json!({"frame":b["frame"],"phase":b["phase"],"previous_phase":a["phase"],
        "gap_us":n(b,"pre_us")-n(a,"pre_us"),"pre_post_us":n(a,"post_us")-n(a,"pre_us"),
        "post_next_us":n(b,"pre_us")-n(a,"post_us"),"observe_us":a["observe_us"],
        "prev_write_us":b["prev_write_us"],"probe_cost_us":b["probe_cost_us"],
        "ready":b["ready"],"upload_us":b["upload_us"],"updates":b["updates"],
        "far_uploads":b["far_uploads"],"roots":b["roots"],"gi_phase":b["gi_phase"]})
}

fn segment(rows: &[Value]) -> Value {
    let mut metrics = BTreeMap::new();
    let ready = |v: &Value| v["ready"] == true;
    let mut phases = BTreeMap::new();
    for v in rows {
        *phases.entry(v["phase"].as_str().unwrap()).or_insert(0usize) += 1;
    }
    for k in COSTS.into_iter().chain(LEVELS).chain(OBS) {
        metrics.insert(
            k,
            distribution(
                rows.iter()
                    .filter(|r| OBS.contains(&k) || ready(r))
                    .map(|r| (n(r, k), n(r, "frame")))
                    .collect(),
            ),
        );
    }
    for (j, key) in ["queue_us", "work_us", "wait_us"].into_iter().enumerate() {
        metrics.insert(
            key,
            distribution(
                rows.iter()
                    .filter(|v| ready(v))
                    .flat_map(|v| {
                        v["jobs"]
                            .as_array()
                            .unwrap()
                            .iter()
                            .map(move |triple| (triple[j].as_u64().unwrap(), n(v, "frame")))
                    })
                    .collect(),
            ),
        );
    }
    for key in ["prev_write_us", "probe_cost_us"] {
        let name = if key == "prev_write_us" {
            "nonzero_write_us"
        } else {
            "nonzero_proof_us"
        };
        metrics.insert(
            name,
            distribution(
                rows.iter()
                    .filter(|r| n(r, key) > 0)
                    .map(|r| (n(r, key), n(r, "frame")))
                    .collect(),
            ),
        );
    }
    let mut gaps = Vec::new();
    let mut outside = Vec::new();
    let mut spikes = Vec::new();
    for w in rows.windows(2) {
        let end = n(&w[1], "frame");
        let gap = n(&w[1], "pre_us") - n(&w[0], "pre_us");
        gaps.push((gap, end));
        outside.push((n(&w[1], "pre_us") - n(&w[0], "post_us"), end));
        if gap > 16_666 {
            spikes.push(end);
        }
    }
    let over = [16_666, 33_333, 50_000, 100_000].map(|t| gaps.iter().filter(|x| x.0 > t).count());
    let max = rows
        .windows(2)
        .max_by_key(|w| n(&w[1], "pre_us") - n(&w[0], "pre_us"))
        .map(|w| spike(&w[0], &w[1]));
    let count =
        |predicate: fn(&Value) -> bool| rows.iter().filter(|v| ready(v) && predicate(v)).count();
    json!({"frames":rows.len(),"phases":phases,"not_ready":rows.iter().filter(|r|!ready(r)).count(),
        "near_incomplete":count(|v|v["loaded"]!=392||v["uploaded"]!=392||v["pending"]!=0),
        "under_81":count(|v|v["roots"]!=81),"fallback_frames":count(|v|v["fallback"]!=0),
        "gi_wait":count(|v|v["gi"]==false&&v["gi_phase"]==0),"gi_fill":count(|v|v["gi_phase"]==2),
        "pre_pre_us":distribution(gaps),"post_next_us":distribution(outside),
        "pre_post_us":distribution(rows.iter().map(|r|(n(r,"post_us")-n(r,"pre_us"),n(r,"frame"))).collect()),
        "over":over,"spike_end_frames":spikes,"longest":max,"metrics":metrics})
}

fn marks(r: &Value) -> Result<Vec<Mark>> {
    let mut marks = vec![("startup", None, "startup", alignment::host(&r["startup"])?)];
    for (i, e) in r["events"].as_array().context("events")?.iter().enumerate() {
        marks.push(("live", Some(i), "event", alignment::host(&e["time"])?));
    }
    marks.push(("finish", None, "finished", alignment::host(&r["finished"])?));
    Ok(marks)
}

pub(super) fn timeline(
    r: &Value,
    report: &Value,
    begin: u64,
    end: u64,
) -> Result<resources::Timeline> {
    let (clock, stages) = alignment::partition(marks(r)?, true, begin, end)?;
    let ranges = report["bands"]
        .as_array()
        .context("bands")?
        .iter()
        .map(|b| serde_json::from_value(b["safe_100ns"].clone()))
        .collect::<Result<Vec<_>, _>>()?;
    Ok((clock, stages, ranges))
}

fn guard(a: Anchor) -> u64 {
    a.guard() + 10_000
}

fn pose(row: &Value, step: &Value) -> Result<()> {
    let close = |x: &Value, y: &Value, sign: f64| -> Result<()> {
        ensure!(
            (x.as_f64().context("actual camera")? - sign * y.as_f64().context("route camera")?)
                .abs()
                < 0.001,
            "camera mismatch"
        );
        Ok(())
    };
    for j in 0..3 {
        close(&row["eye"][j], &step["eye"][j], 1.)?;
    }
    close(&row["rotation"][0], &step["pitch"], 1.)?;
    close(&row["rotation"][1], &step["yaw"], -1.)?;
    ensure!(
        row["rotation"][2].as_f64() == Some(0.) && row["virtual"] == true && row["online"] == true,
        "camera or input"
    );
    Ok(())
}

fn endpoint(v: &Value) -> Value {
    [
        "frame",
        "phase",
        "generation",
        "epoch",
        "center",
        "roots",
        "columns",
        "wanted",
        "active",
        "fallback",
        "discarded",
        "stale",
        "expired",
        "loaded",
        "uploaded",
        "pending",
        "eye",
        "body",
        "rotation",
        "vegetation",
        "gi",
        "gi_phase",
        "stamp",
    ]
    .into_iter()
    .map(|k| (k.to_string(), v[k].clone()))
    .collect()
}

pub(super) fn analyze(r: &Value, rows: &[Value], route: &Value) -> Result<Value> {
    check(rows)?;
    let marks = marks(r)?;
    let (clock, _) = alignment::partition(marks.clone(), true, 0, u64::MAX)?;
    let [offset_min, offset_max]: [u64; 2] =
        serde_json::from_value(clock["common_offset_100ns"].clone())?;
    let events = r["events"].as_array().context("events")?;
    ensure!(
        events[0]["frame"] == 0 && events.last().context("clean")?["frame"] == rows.len(),
        "incomplete run"
    );
    let mut bands = Vec::new();
    let motion = route["motion"].as_array().context("B2 motion")?;
    let mut crossings = Vec::new();
    let mut boundaries = Vec::new();
    let mut labels = BTreeMap::<&str, usize>::new();
    let mut keys = Vec::new();
    for (i, e) in events.iter().enumerate() {
        let label = e["label"].as_str().context("label")?;
        let mut key = label.to_owned();
        if labels.contains_key(label) {
            key += &format!("-{i}");
        }
        labels.insert(label, i);
        keys.push(key);
        let f = n(e, "frame") as usize;
        if label == "cross" {
            let actual = &rows[f - 1];
            let reference = motion
                .iter()
                .find(|v| v["center"] == actual["center"])
                .context("B2 crossing")?;
            crossings
                .push(json!({"observed":endpoint(actual),"first_reference_in_center":reference}));
        }
        boundaries.push(json!({"event":e,"state":f.checked_sub(1).map(|j|endpoint(&rows[j]))}));
    }
    let mut add = |name: String, l: usize, h: usize| -> Result<()> {
        let a = marks[l + 1].3;
        let b = marks[h + 1].3;
        let start = n(&events[l], "frame") as usize;
        let stop = n(&events[h], "frame") as usize;
        let safe = [a.ft + guard(a), b.ft.saturating_sub(guard(b))];
        let mut band = segment(rows.get(start..stop).context("band")?);
        band["name"] = json!(name);
        band["events"] = json!([l, h]);
        band["frames_open_closed"] = json!([start, stop]);
        band["elapsed_us"] = json!(b.after - a.before);
        band["safe_100ns"] = json!((safe[0] < safe[1]).then_some(safe));
        bands.push(band);
        Ok(())
    };
    for (i, pair) in keys.windows(2).enumerate() {
        add(format!("{}..{}", pair[0], pair[1]), i, i + 1)?;
    }
    for (name, left, right) in [
        ("cold", "forest_tp", "forest_full"),
        ("forest_hold", "forest_full", "forest"),
        ("flight", "takeoff", "release"),
        ("recovery", "release", "landing_full"),
        ("landing_hold", "landing_full", "landing"),
        ("mountain", "mountain_tp", "mountain"),
        ("cave", "cave_tp", "cave"),
        ("castle", "castle_tp", "castle"),
        ("gallery", "gallery_tp", "gallery"),
        ("restart", "restart", "resident"),
        ("shutdown", "leave", "clean"),
    ] {
        add(name.to_owned(), labels[left], labels[right])?;
    }
    let first = |label: &str| {
        events
            .iter()
            .position(|e| e["label"] == label)
            .context("missing event")
    };
    add("startup_to_forest".into(), 0, first("forest_tp")?)?;
    add("targets".into(), first("gallery")?, first("before")?)?;
    add("save".into(), first("leave")?, first("clean")?)?;
    let takeoff = &rows[n(&events[labels["takeoff"]], "frame") as usize - 1];
    pose(takeoff, &route["sites"]["takeoff"])?;
    let mut shots = vec![];
    for (i, v) in r["views"].as_array().context("views")?.iter().enumerate() {
        let row = &rows[n(v, "frame") as usize - 1];
        pose(row, &route["steps"][0])?;
        ensure!(
            events
                .iter()
                .any(|e| e["label"] == v["name"] && e["frame"] == v["frame"])
                && v["far"] == row["far"]
                && v["inventory"] == row["inventory"]
                && v["weather"] == row["weather"]
                && v["shadow_distance"].as_f64() == Some(100.),
            "view {i}"
        );
        let vector = |k: &str| -> Result<[f64; 3]> {
            let s = v[k].as_str().context("view vector")?;
            let xyz = s
                .strip_prefix('(')
                .and_then(|s| s.strip_suffix(')'))
                .context("vector")?;
            Ok(serde_json::from_str(&format!("[{xyz}]"))?)
        };
        pose(
            &json!({"eye":vector("eye")?,"rotation":vector("rotation")?,"online":true,"virtual":true}),
            &route["steps"][0],
        )?;
    }
    for (i, e) in r["edits"].as_array().context("edits")?.iter().enumerate() {
        let start = n(e, "submitted_frame") as usize;
        let stop = n(e, "post_frame") as usize;
        let edited = events
            .iter()
            .filter(|v| v["label"] == "edited")
            .nth(i)
            .context("edit event")?;
        ensure!(
            start == n(&r["views"][i], "frame") as usize + 1 && stop <= n(edited, "frame") as usize,
            "edit binding"
        );
        for v in &rows[start - 1..n(edited, "frame") as usize] {
            pose(v, &route["steps"][i + 1])?;
        }
        let mut add_shot = |label: &str, begin: u64, end: u64, slice: &[Value]| {
            let safe = [offset_max + 10 * begin, offset_min + 10 * end];
            let mut band = segment(slice);
            band["name"] = json!(format!("hit{}_{label}", i + 1));
            band["elapsed_us"] = json!(end - begin);
            band["safe_100ns"] = json!((safe[0] < safe[1]).then_some(safe));
            bands.push(band);
        };
        add_shot(
            "input_post",
            n(e, "end_us"),
            n(e, "post_us"),
            &rows[start..stop],
        );
        for key in ["authority", "post"] {
            let j = n(e, &format!("{key}_frame")) as usize;
            let v = &rows[j - 1];
            add_shot(
                key,
                n(v, "pre_us"),
                n(v, "post_us"),
                std::slice::from_ref(v),
            );
        }
        shots.push(json!({"input":e,"frames":rows[start..stop].iter().map(|v|json!({
            "frame":v["frame"],"pre_us":v["pre_us"],"post_us":v["post_us"],"roots":v["roots"],
            "updates":v["updates"],"mesh_us":v["mesh_us"],"upload_us":v["upload_us"]})).collect::<Vec<_>>()}));
    }
    Ok(
        json!({"clock":clock,"startup":r["startup"],"finished":r["finished"],"events":boundaries,
        "motion":{"reference_steps":motion.len(),"crossings":crossings,
            "reference_landing":route["sites"]["landing"],"reference_reconnect":route["sites"]["reconnected"]},
        "bands":bands,"hits":shots,"all":segment(rows),
        "spikes":rows.windows(2).filter(|w|n(&w[1],"pre_us")-n(&w[0],"pre_us")>16_666)
            .map(|w|spike(&w[0],&w[1])).collect::<Vec<_>>() }),
    )
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn reject_frame_clock_and_overhead_errors() {
        let mut row = json!({"phase":"test","ready":false,"gi":true,"pre_us":5,"post_us":10});
        for k in COSTS.into_iter().chain(LEVELS).chain(OBS) {
            row[k] = json!(0);
        }
        assert!(check(std::slice::from_ref(&row)).is_ok());
        assert!(check(&[row.clone(), row.clone()]).is_err());
        for (k, value) in [
            ("post_us", 4),
            ("prev_write_us", 6),
            ("observe_us", 6),
            ("roots", 82),
        ] {
            let mut bad = row.clone();
            bad[k] = json!(value);
            assert!(check(&[bad]).is_err());
        }
    }

    #[test]
    fn nearest_rank_keeps_spikes_and_empty() {
        assert!(distribution(vec![]).is_null());
        let d = distribution((1..=100).rev().map(|i| (i, i + 4)).collect());
        assert_eq!(
            [&d["p50"], &d["p95"], &d["p99"], &d["max_frame"]],
            [&json!(50), &json!(95), &json!(99), &json!(104)]
        );
    }
}
