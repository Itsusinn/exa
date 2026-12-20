//! Post-exit validation of long runs. Only observation times come from the
//! running client. The package describes intent, never measured coordinates.
use super::*;
use records::{fields, number};
#[path = "live_cut.rs"]
mod cut;

fn event<'a>(r: &'a Value, name: &str) -> Result<&'a Value> {
    r["events"]
        .as_array()
        .context("events")?
        .iter()
        .find(|e| e["label"] == name)
        .with_context(|| format!("no {name}"))
}
fn frame(v: &Value) -> Result<usize> {
    (number(v, "frame")? as usize)
        .checked_sub(1)
        .context("frame zero")
}
fn close(a: &Value, b: &Value) -> Result<bool> {
    Ok(
        (a.as_f64().context("observed coordinate")? - b.as_f64().context("expected coordinate")?)
            .abs()
            < 0.01,
    )
}
fn site(rows: &[Value], r: &Value, name: &str, pose: &Value) -> Result<Value> {
    let end = frame(event(r, name)?)?;
    let launch = if name == "landing" {
        "release".to_owned()
    } else {
        format!("{name}_tp")
    };
    let start = event(r, &launch)?;
    let origin = number(&start["time"], "before_us")?;
    let stamps = |label: &str| -> Result<u64> {
        let e = event(r, &format!("{name}_{label}"))?;
        number(&e["time"], "after_us")?
            .checked_sub(origin)
            .context("negative duration")
    };
    let near = frame(event(r, &format!("{name}_near"))?)?;
    fields(
        &rows[near],
        &json!({"uploaded":392,"pending":0,"loaded":392}),
    )?;
    let segment = &rows[frame(start)?..=end];
    let phase = format!("{name}_hold");
    let hold = segment
        .iter()
        .filter(|x| x["phase"] == phase)
        .collect::<Vec<_>>();
    let first = hold.first().context("no hold")?;
    let last = hold.last().context("no hold")?;
    ensure!(
        hold.len() == frame(last)? - frame(first)? + 1,
        "interrupted hold"
    );
    let duration = number(last, "post_us")? - number(first, "pre_us")?;
    let full = matches!(name, "forest" | "landing");
    ensure!(
        duration
            >= match name {
                "forest" => 10_000_000,
                "landing" => 2_500_000,
                _ => 800_000,
            },
        "short hold"
    );
    for row in &hold {
        fields(
            row,
            &json!({"generation":last["generation"],"epoch":last["epoch"],"center":pose["center"],"online":true,
            "virtual":true,"flying":true,"hud":true,"loaded":392,"pending":0,"uploaded":392,"gi":true,"gi_phase":1}),
        )?;
        ensure!(
            number(row, "weather")? > 0
                && number(row, "calls")? > 0
                && row["epoch"] == row["bridge_epoch"],
            "site presentation"
        );
        if full {
            fields(
                row,
                &json!({"roots":81,"columns":82944,"fallback":0,"stamp":last["stamp"],"far_uploads":0}),
            )?;
        }
        if name == "forest" {
            ensure!(number(row, "vegetation")? > 0, "empty forest");
        }
    }
    ensure!(
        last["frame"] == end + 1
            && close(&last["rotation"][0], &pose["pitch"])?
            && close(
                &last["rotation"][1],
                &json!(-pose["yaw"].as_f64().context("yaw")?)
            )?,
        "wrong camera"
    );
    let fill = segment
        .iter()
        .filter(|x| x["gi_phase"] == 2 && x["gi"] == true)
        .count();
    if name != "landing" {
        ensure!(
            segment
                .iter()
                .any(|x| x["gi_phase"] == 0 && x["gi"] == false)
                && segment
                    .iter()
                    .any(|x| x["gi_phase"] == 2 && x["fill"] == 36 && x["gi"] == true),
            "GI recovery"
        );
    }
    let mut metrics = json!({"fill_frames":fill,"hold_frames":hold.len(),"hold_us":duration,"eye":last["eye"],"reference_eye":pose["eye"],
        "near_us":stamps("near")?,"guard_us":stamps("guard")?});
    if name != "landing" {
        let arrived = frame(event(r, &format!("{name}_arrived"))?)?;
        for j in 0..3 {
            let feet = pose["eye"][j].as_f64().context("eye")? - if j == 1 { 1.58 } else { 0. };
            ensure!(
                close(&rows[arrived]["body"][j], &json!(feet))?
                    && close(&last["eye"][j], &pose["eye"][j])?,
                "wrong site"
            );
        }
        metrics["arrived_us"] = json!(stamps("arrived")?);
    }
    if full {
        metrics["coverage_us"] = json!(stamps("coverage")?);
        metrics["full_us"] = json!(stamps("full")?);
    }
    let probes = segment
        .iter()
        .filter_map(|x| x["probe_us"].as_u64().filter(|n| *n > 0))
        .collect::<Vec<_>>();
    metrics["max_probe_gap_us"] = json!(probes.windows(2).map(|w| w[1].saturating_sub(w[0])).max());
    Ok(metrics)
}

fn flight(rows: &[Value], r: &Value, route: &Value) -> Result<Value> {
    let start = frame(event(r, "takeoff")?)?;
    let end = frame(event(r, "release")?)?;
    let first = &rows[start];
    let mut x = first["center"][0].as_i64().context("x")?;
    let mut epoch = number(first, "epoch")?;
    let mut crosses = vec![];
    let mut expected_cross = r["events"]
        .as_array()
        .context("events")?
        .iter()
        .filter(|e| e["label"] == "cross");
    for row in &rows[start + 1..=end] {
        fields(
            row,
            &json!({"phase":"strafe","left":true,"sprint":true,"virtual":true,"flying":true,"online":true}),
        )?;
        let next = row["center"][0].as_i64().context("flight center")?;
        if x != next {
            ensure!(
                expected_cross
                    .next()
                    .is_some_and(|e| e["frame"] == row["frame"])
                    && next == x - 1
                    && row["center"][1] == first["center"][1]
                    && number(row, "epoch")? > epoch,
                "bad crossing"
            );
            x = next;
            epoch = number(row, "epoch")?;
            crosses.push(json!({"frame":row["frame"],"body":row["body"],"epoch":epoch,"x":x,"roots":row["roots"]}));
        }
    }
    ensure!(
        crosses.len() == 4 && rows[end]["center"] == route["sites"]["landing"]["center"],
        "missing boundary"
    );
    Ok(
        json!({"crossings":crosses,"duration_us":number(&rows[end],"post_us")?-number(first,"post_us")?}),
    )
}

pub(super) fn verify(
    out: &Path,
    r: &Value,
    rows: &[Value],
    route: &Value,
    no_readback: bool,
    hashes: &mut Vec<String>,
) -> Result<Value> {
    validate_tour(route)?;
    let mut evidence = json!({"flight":flight(rows,r,route)?});
    for (index, row) in rows.iter().enumerate() {
        for k in [
            "pre_us",
            "post_us",
            "observe_us",
            "prev_write_us",
            "probe_cost_us",
            "probe_us",
            "calls",
            "primitives",
            "upload_us",
            "mesh_us",
            "geometry_us",
            "far_us",
            "sync_us",
            "updates",
            "far_uploads",
        ] {
            number(row, k)?;
        }
        let probe = number(row, "probe_us")?;
        if probe > 0 {
            ensure!(
                index > 0
                    && probe >= number(&rows[index - 1], "post_us")?
                    && probe <= number(row, "pre_us")?,
                "probe order"
            );
        }
        if row["ready"] == true {
            let jobs = row["jobs"].as_array().context("jobs")?;
            ensure!(
                jobs.len() as u64 == number(row, "updates")?
                    && jobs.iter().all(|j| j
                        .as_array()
                        .is_some_and(|a| a.len() == 3 && a.iter().all(Value::is_u64))),
                "near timings"
            );
        }
    }
    for name in ["forest", "landing", "mountain", "cave", "castle", "gallery"] {
        evidence[name] = site(rows, r, name, &route["sites"][name]).with_context(|| name)?;
        if !no_readback {
            let h = super::image(&out.join(format!("{name}.png")))?;
            ensure!(!hashes.contains(&h), "duplicate site");
            hashes.push(h);
        }
    }
    for e in r["events"].as_array().context("events")? {
        let n = number(e, "frame")? as usize;
        if n > 0 {
            ensure!(
                number(&rows[n - 1], "post_us")? <= number(&e["time"], "before_us")?,
                "event before post"
            );
        }
        if let Some(next) = rows.get(n) {
            ensure!(
                number(&e["time"], "after_us")? <= number(next, "pre_us")?,
                "event after next pre"
            );
        }
    }
    let mut summaries = vec![];
    let mut labels = Vec::new();
    let mut last = 0;
    for line in BufReader::new(File::open(out.join("cuts.jsonl"))?).lines() {
        let v = records::parse(&line?)?;
        let j = frame(&v)?;
        ensure!(j >= last && j < rows.len(), "cut order");
        last = j;
        let result = cut::verify(&v, &rows[j]).with_context(|| format!("cut {j}"))?;
        ensure!(
            rows.get(j + 1)
                .is_some_and(|next| next["pre_us"].as_u64() >= v["checked_us"].as_u64()),
            "cut after next frame"
        );
        let mut name = v["label"].as_str().context("cut")?.to_owned();
        if name.ends_with("_candidate") {
            if result["full"] != true {
                continue;
            }
            name = name.replace("_candidate", "_full");
        }
        labels.push((name, j));
        summaries.push(result);
    }
    let expected = r["events"]
        .as_array()
        .context("events")?
        .iter()
        .filter_map(|e| {
            let n = e["label"].as_str()?;
            (matches!(
                n,
                "forest" | "landing" | "mountain" | "cave" | "castle" | "gallery" | "cross"
            ) || n.ends_with("_guard")
                || n.ends_with("_coverage")
                || n.ends_with("_full"))
            .then(|| (n.to_owned(), frame(e).unwrap_or(usize::MAX)))
        })
        .collect::<Vec<_>>();
    ensure!(labels == expected, "missing cut");
    evidence["cuts"] = json!(summaries);
    Ok(evidence)
}

// Never promote a crashed run to a successful audit. Recover only the
// newline-terminated records needed to inspect already published cuts.
#[test]
#[ignore = "diagnostic only, requires EXA_LONG_FAILED"]
fn interrupted_cuts() -> Result<()> {
    let dir = PathBuf::from(env::var("EXA_LONG_FAILED")?);
    let launch = records::parse(&fs::read_to_string(dir.join("launch.json"))?)?;
    fields(&launch, &json!({"profile":LONG,"passed":false}))?;
    let out = dir.join("out");
    let complete = |name: &str| -> Result<String> {
        let mut bytes = fs::read(out.join(name))?;
        let n = bytes
            .iter()
            .rposition(|b| *b == b'\n')
            .context("no complete rows")?
            + 1;
        println!(
            "diagnostic {name}: discarded {} trailing bytes",
            bytes.len() - n
        );
        bytes.truncate(n);
        Ok(String::from_utf8(bytes)?)
    };
    let frames = complete("frames.jsonl")?;
    let lines = frames.lines().collect::<Vec<_>>();
    let last = records::parse(lines.last().context("missing frames")?)?;
    ensure!(last["frame"] == lines.len(), "last frame");
    println!("last complete {last}");
    for line in complete("cuts.jsonl")?.lines() {
        let v = records::parse(line)?;
        let j = frame(&v)?;
        let row = records::parse(lines.get(j).context("no matching frame")?)?;
        ensure!(row["frame"] == j + 1, "wrong frame");
        println!(
            "partial {}",
            cut::verify(&v, &row).with_context(|| format!("cut {j}"))?
        );
    }
    Ok(())
}
