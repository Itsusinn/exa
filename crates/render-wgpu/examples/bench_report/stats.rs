use super::events::Event;
use crate::comparison::records::{fields, number};
use anyhow::{ensure, Context, Result};
use exa_render_scene::Frame;
use serde::Serialize;
use serde_json::{json, Value};
use std::collections::BTreeMap;

type Measures = BTreeMap<&'static str, u64>;

#[derive(Serialize)]
pub struct Sample {
    key: Value,
    scene: String,
    camera: Value,
    work: Measures,
    begin: u64,
    start: u64,
    post: u64,
    endpoint: u64,
    end: u64,
    gpu_done: Option<u64>,
    phases: Measures,
    intervals: Measures,
}

fn intervals(previous: Option<&Sample>, s: &Sample) -> Measures {
    let Some(p) = previous else {
        return Measures::new();
    };
    let mut values = Measures::from([
        ("primary", s.endpoint - p.endpoint),
        ("start", s.start - p.start),
        ("begin", s.begin - p.begin),
        ("end", s.end - p.end),
        ("gap", s.begin - p.end),
    ]);
    if s.gpu_done.is_some() {
        values.insert("submit_return", s.post - p.post);
    }
    values
}

fn draws(row: &Value, reference: &Value, godot: bool) -> Result<()> {
    let (host, key) = if godot {
        ("godot_viewport", "primitives")
    } else {
        ("wgpu_submission", "triangles")
    };
    let d = &reference[host];
    if d.get("shadow_calls").is_some() {
        fields(
            row,
            &json!({"shadow_calls":d["shadow_calls"],"shadow_primitives":d["shadow_primitives"]}),
        )
        .context("shadows differ from audited baseline")?;
    }
    fields(row, &json!({"draw_calls":d["calls"],"primitives":d[key]}))
        .context("draw differs from audited baseline")
}

// Called on a verified pass only. The non-overlapping spans partition begin..end.
pub fn sample(
    row: &Value,
    f: &Frame,
    i: usize,
    reference: &Value,
    prior: Option<&Sample>,
    index: usize,
) -> Result<Sample> {
    let b = &f.batches[i];
    let godot = row.get("presentation").is_none();
    draws(row, reference, godot)?;
    if godot {
        fields(
            row,
            &json!({"name":f.name,"edit":f.edit,"cut":f.cut,"gate":f.gate,
            "last":i+1==f.batches.len(),"center":f.center,"epoch":f.replay_epoch,
            "network_epoch":f.network_epoch,"sim_tick":f.sim_tick,"logical_ms":f.logical_ms}),
        )?;
    }
    let t = |k| number(row, k);
    let start = t("start_us")?;
    let ready = t("ready_us")?;
    let switched = t("switched_us")?;
    let published = t("published_us")?;
    let checked = t("checked_us")?;
    let pre = t("pre_draw_us")?;
    let post = t("post_draw_us")?;
    let end = t("end_us")?;
    let api = t("upload_api_us")?;
    let mut phases = Measures::from([
        ("build_upload", ready - start),
        ("switch", switched - ready),
        ("release", published - switched),
        ("prepare", checked - published),
        ("before_draw", pre - checked),
    ]);
    let (begin, endpoint, gpu_done) = if godot {
        phases.insert("host_draw", post - pre);
        (start, post, None)
    } else {
        let p = |k| number(&row["presentation"], k);
        let begin = p("begin_us")?;
        let acquire = p("acquire_us")?;
        let acquired = p("acquired_us")?;
        let encoded = t("encoded_us")?;
        let submit = t("submit_us")?;
        let present = p("present_us")?;
        let returned = p("returned_us")?;
        phases.extend([
            ("before_acquire", acquire - begin),
            ("acquire", acquired - acquire),
            ("after_acquire", start - acquired),
            ("encode", encoded - pre),
            ("finish_encoding", submit - encoded),
            ("submit", post - submit),
            ("before_present", present - post),
            ("present", returned - present),
        ]);
        (begin, returned, Some(t("gpu_done_us")?))
    };
    phases.insert("tail", end - endpoint);
    ensure!(
        phases.values().sum::<u64>() == end - begin,
        "phase partition"
    );
    let mut work = Measures::from([
        ("uploads", b.upload.len() as u64),
        ("released", b.release.len() as u64),
        ("selected", b.visible.len() as u64),
        ("nested_upload_api_us", api),
    ]);
    for key in [
        "empty",
        "upload_api_calls",
        "upload_triangles",
        "visible_triangles",
        "visible_objects",
        "gallery_instances",
        "draw_calls",
        "primitives",
    ] {
        work.insert(key, t(key)?);
    }
    if row.get("terrain_layout").is_some() {
        work.insert("upload_bytes", t("upload_bytes")?);
    }
    if reference["godot_viewport"].get("shadow_calls").is_some() {
        for key in ["shadow_calls", "shadow_primitives"] {
            work.insert(key, t(key)?);
        }
    }
    let mut s = Sample {
        key: json!({"index":index,"session":f.session,"tick":f.tick,"batch":i,"draw_frame":row["draw_frame"]}),
        scene: f.name.clone(),
        camera: json!({"eye":f.eye,"yaw":f.yaw,"pitch":f.pitch}),
        work,
        begin,
        start,
        post,
        endpoint,
        end,
        gpu_done,
        phases,
        intervals: Measures::new(),
    };
    s.intervals = intervals(prior, &s);
    Ok(s)
}

fn distribution(mut values: Vec<(u64, &Sample)>) -> Value {
    values.sort_by_key(|x| x.0);
    let n = values.len();
    let Some(&(max, slow)) = values.last() else {
        return json!({"n":0});
    };
    let rank = |p: usize| values[(p * n).div_ceil(100) - 1].0;
    let above = |threshold| n - values.partition_point(|v| v.0 <= threshold);
    json!({"n":n,"p50":rank(50),"p95":rank(95),"p99":rank(99),"max":max,
        "gt_16667":above(16667),"gt_33333":above(33333),"gt_50000":above(50000),
        "slowest":slow.key,"camera":slow.camera,"uploads":slow.work["uploads"],"upload_triangles":slow.work["upload_triangles"]})
}

fn summary(rows: &[Sample]) -> Value {
    let mut work = Measures::new();
    let mut phases = Measures::new();
    let mut intervals = BTreeMap::<_, Vec<_>>::new();
    for row in rows {
        for (k, v) in &row.work {
            *work.entry(k).or_default() += v;
        }
        for (k, v) in &row.phases {
            *phases.entry(k).or_default() += v;
        }
        for (&key, &value) in &row.intervals {
            intervals.entry(key).or_default().push((value, row));
        }
    }
    intervals.entry("primary").or_default();
    let stats = intervals
        .into_iter()
        .map(|(key, v)| (key, distribution(v)))
        .collect::<BTreeMap<_, _>>();
    let first = &rows[0];
    let last = &rows[rows.len() - 1];
    json!({"scene":first.scene,"first":first.key,"last":last.key,"batches":rows.len(),
        "begin":first.begin,"end":last.end,"span":last.end-first.begin,
        "work":work,"phases":phases,"intervals":stats})
}

pub fn pass(rows: &[Sample], events: &[Event], record: &Value, next: &Value) -> Result<Value> {
    let first = rows.first().context("empty pass")?;
    let begin = number(&record["begin"], "after_us")?;
    let end = number(&record["end"], "before_us")?;
    let closed = number(&record["closed"], "before_us")?;
    let reset = number(&record["reset"], "before_us")?;
    let scenes = rows
        .chunk_by(|a, b| a.scene == b.scene)
        .map(summary)
        .collect::<Vec<_>>();
    let milestones = events
        .iter()
        .map(|e| {
            let origin = &rows[e.start];
            let hit = &rows[e.hit];
            json!({"facts":e.facts, "from":origin.key, "to":hit.key, "start":origin.start,
            "endpoint":hit.endpoint, "latency":hit.endpoint-origin.start,
            "including_acquire":hit.endpoint-origin.begin,
            "callback_latency":hit.gpu_done.map(|v|v-origin.start)})
        })
        .collect::<Vec<_>>();
    let mut totals = summary(rows);
    totals.as_object_mut().unwrap().remove("scene");
    Ok(
        json!({"pass":record["pass"],"begin":begin,"end":end,"replay":end-begin,
        "close_count":record["close"].as_array().context("close")?.len(),
        "remaining_ids":record["remaining_ids"],"remaining_objects":record["remaining_objects"],
        "blank_draw_frame":record["blank_draw_frame"],
        "close":closed-number(&record["end"],"after_us")?,
        "reset":reset-number(&record["closed"],"after_us")?,
        "after_reset":number(next,"before_us")?-number(&record["reset"],"after_us")?,
        "first":first,"first_endpoint_from_begin":first.endpoint-begin,"first_endpoint_from_start":first.endpoint-first.start,
        "totals":totals,"scenes":scenes,"events":milestones}),
    )
}

pub fn lifecycle(r: &Value) -> Result<Value> {
    let span = |a: &str, b: &str| -> Result<u64> {
        Ok(number(&r[b], "before_us")? - number(&r[a], "after_us")?)
    };
    let mut output = json!({"startup_to_load":span("startup","load_begin")?,"load":r["load_us"],
        "load_span":span("load_begin","load_end")?,"initialize":span("load_end","initialized")?,
        "before_passes":number(&r["passes"][0]["begin"],"before_us")?-number(&r["initialized"],"after_us")?,
        "finished_to_cleaned":span("finished","cleaned")?,"startup_to_cleaned":span("startup","cleaned")?});
    if r["mode"] == "window" {
        let config = &r["window"]["configurations"][0];
        ensure!(
            number(config, "start_us")? >= number(&r["load_end"], "after_us")?
                && number(config, "end_us")? <= number(&r["initialized"], "before_us")?,
            "surface configuration outside initialization"
        );
        let drained = number(r, "drained_us")?;
        output["drain"] = json!(drained - number(r, "drain_start_us")?);
        output["write"] = json!(span("write_begin", "write_end")?);
    }
    Ok(output)
}

#[cfg(test)]
mod tests {
    use super::*;
    fn point(t: u64) -> Sample {
        Sample {
            key: json!(t),
            scene: String::new(),
            camera: Value::Null,
            work: Measures::from([("uploads", 0), ("upload_triangles", 0)]),
            begin: t,
            start: t,
            post: t,
            endpoint: t,
            end: t,
            gpu_done: None,
            phases: Measures::new(),
            intervals: Measures::new(),
        }
    }
    #[test]
    fn nearest_rank_strict_threshold_and_pass_reset() {
        let s = point(1);
        let d = distribution([50001, 16667, 33333, 50000].map(|v| (v, &s)).to_vec());
        fields(
            &d,
            &json!({"p50":33333,"p95":50001,"p99":50001,"gt_16667":3,"gt_33333":2,"gt_50000":1}),
        )
        .unwrap();
        let d = distribution((1..=100).map(|v| (v, &s)).collect());
        assert_eq!(d["p95"], 95);
        assert_eq!(d["p99"], 99);
        assert_eq!(intervals(Some(&s), &point(5))["primary"], 4);
        assert!(intervals(None, &point(50000)).is_empty());
        assert_eq!(summary(&[s])["intervals"]["primary"], json!({"n":0}));
    }
    #[test]
    fn daylight_checks_both_shadow_counters() {
        let reference = json!({"godot_viewport":{"calls":2,"primitives":11,"shadow_calls":3,"shadow_primitives":9}});
        let mut row =
            json!({"draw_calls":2,"primitives":11,"shadow_calls":3,"shadow_primitives":9});
        draws(&row, &reference, true).unwrap();
        for k in ["shadow_calls", "shadow_primitives"] {
            let original = row[k].take();
            assert!(draws(&row, &reference, true).is_err());
            row[k] = original;
        }
    }
    #[test]
    fn viewport_must_match_same_batch() {
        let reference = json!({"godot_viewport":{"calls":2,"primitives":11},"wgpu_submission":{"calls":3,"triangles":19}});
        let row = json!({"draw_calls":2,"primitives":11});
        draws(&row, &reference, true).unwrap();
        assert!(draws(&row, &reference, false).is_err());
        assert!(draws(&json!({"draw_calls":2,"primitives":10}), &reference, true).is_err());
    }
}
