//! Reconstruct first observations from the raw frame sequence post-exit.
use super::*;
use records::{fields, number};

#[path = "live_tour.rs"]
mod live_tour;
fn image(path: &Path) -> Result<String> {
    let bytes = fs::read(path)?;
    let mut reader = png::Decoder::new(std::io::Cursor::new(&bytes)).read_info()?;
    let info = reader.info();
    ensure!(
        info.width == 1280
            && info.height == 800
            && info.color_type == png::ColorType::Rgb
            && info.bit_depth == png::BitDepth::Eight,
        "invalid live PNG"
    );
    let mut pixels = vec![0; 1280 * 800 * 3];
    reader.next_frame(&mut pixels)?;
    reader.finish()?;
    ensure!(
        pixels.as_chunks::<3>().0.iter().any(|p| p != &pixels[..3]),
        "blank capture"
    );
    Ok(sha256(&pixels))
}

fn events(r: &Value) -> Result<()> {
    let names = [
        "start",
        "connected",
        "flight",
        "destination",
        "resident",
        "before",
        "edited",
        "left",
        "edited",
        "right",
        "leave",
        "saved",
        "clean",
        "restart",
        "connected",
        "flight",
        "destination",
        "resident",
        "reopen",
        "leave",
        "saved",
        "clean",
    ];
    let mut names = names.to_vec();
    if r["profile"] == LONG {
        let mut extra = vec![
            "forest_tp",
            "forest_arrived",
            "forest_near",
            "forest_guard",
            "forest_coverage",
            "forest_full",
            "forest",
            "takeoff",
            "cross",
            "cross",
            "cross",
            "cross",
            "release",
            "landing_near",
            "landing_guard",
            "landing_coverage",
            "landing_full",
            "landing",
        ];
        extra.extend([
            "mountain_tp",
            "mountain_arrived",
            "mountain_near",
            "mountain_guard",
            "mountain",
            "cave_tp",
            "cave_arrived",
            "cave_near",
            "cave_guard",
            "cave",
            "castle_tp",
            "castle_arrived",
            "castle_near",
            "castle_guard",
            "castle",
            "gallery_tp",
            "gallery_arrived",
            "gallery_near",
            "gallery_guard",
            "gallery",
        ]);
        names.splice(3..3, extra);
    }
    let events = r["events"].as_array().context("timeline")?;
    ensure!(events.len() == names.len(), "timeline length");
    let mut time = number(&r["startup"], "after_us")?;
    let mut frame = 0;
    for (event, label) in events.iter().zip(names) {
        let anchor = &event["time"];
        let next = number(event, "frame")?;
        ensure!(
            event["label"] == label
                && frame <= next
                && next <= number(r, "frames")?
                && time <= number(anchor, "before_us")?
                && number(anchor, "before_us")? <= number(anchor, "after_us")?
                && number(anchor, "unix_us")? > 0,
            "event {label}"
        );
        frame = next;
        time = number(anchor, "after_us")?;
    }
    ensure!(time <= number(&r["finished"], "before_us")?, "finish order");
    Ok(())
}

fn edit(rows: &[Value], e: &Value, i: usize, step: &Value) -> Result<Value> {
    fields(
        e,
        &json!({"index":i,"item":"exa:plank","hit":step["edit"]["voxel"],"pointer":"virtual","b2_tick":step["tick"]}),
    )?;
    let submit = number(e, "submitted_frame")? as usize;
    let before = rows
        .get(submit.checked_sub(1).context("first input")?)
        .context("submit")?;
    let start = number(e, "begin_us")?;
    let end = number(e, "end_us")?;
    let range = rows[submit..]
        .iter()
        .take_while(|r| r["phase"] == "edited")
        .collect::<Vec<_>>();
    ensure!(
        start >= number(before, "post_us")?
            && end >= start
            && end <= number(range.first().context("edit frames")?, "pre_us")?,
        "input order"
    );
    fields(
        before,
        &json!({"meshes":e["meshes"],"revision":e["revision"],"inventory":e["inventory"],"virtual":true}),
    )?;
    ensure!(before["far"][i] == e["far"], "wrong far base");
    let mut times = json!({"call_us":end-start});
    let mut last = 0;
    for label in ["authority", "inventory", "mesh0", "mesh1", "far"] {
        let j = usize::from(label == "mesh1");
        let mesh = label.starts_with("mesh");
        let found = range
            .iter()
            .find(|r| match label {
                "authority" => {
                    r["cells"][i] == "air" && r["revision"].as_u64() > e["revision"].as_u64()
                }
                "inventory" => {
                    r["credited"] == true && r["inventory"].as_u64() > e["inventory"].as_u64()
                }
                "far" => (0..2).all(|k| r["far"][i][k].as_u64() > e["far"][k].as_u64()),
                _ => r["selected"][j] == true && r["meshes"][j] != e["meshes"][j],
            })
            .with_context(|| format!("no {label}"))?;
        let us = number(found, "pre_us")?;
        let frame = number(found, "frame")?;
        if mesh {
            fields(
                &e[label],
                &json!({"us":us,"frame":frame,"id":found["meshes"][j]}),
            )?;
            ensure!(
                frame >= number(e, "authority_frame")? && number(found, "updates")? > 0,
                "stale replacement"
            );
        } else {
            ensure!(
                number(e, &format!("{label}_frame"))? == frame
                    && number(e, &format!("{label}_us"))? == us,
                "wrong first {label}"
            );
        }
        if label != "far" {
            last = last.max(frame);
        } else {
            ensure!(e["next_far"] == found["far"][i], "far receipt");
        }
        times[format!("{label}_us")] = json!(us - end);
    }
    let post = range
        .iter()
        .find(|r| {
            r["frame"].as_u64() >= Some(last)
                && r["selected"] == json!([true, true])
                && r["credited"] == true
        })
        .context("no selected post")?;
    ensure!(
        post["frame"] == e["post_frame"]
            && post["post_us"] == e["post_us"]
            && post["meshes"] == json!([e["mesh0"]["id"], e["mesh1"]["id"]]),
        "post order"
    );
    times["post_us"] = json!(number(post, "post_us")? - end);
    Ok(times)
}

pub(super) fn verify(out: &Path, r: &Value, no_readback: bool, route: &Value) -> Result<Value> {
    Ok(verified_rows(out, r, no_readback, route)?.0)
}

pub(super) fn verified_rows(
    out: &Path,
    r: &Value,
    no_readback: bool,
    route: &Value,
) -> Result<(Value, Vec<Value>)> {
    events(r)?;
    ensure!(r["profile"] == route["profile"], "profile mismatch");
    let long = r["profile"] == LONG;
    let logs = if long { 3 } else { 2 };
    let images = match (no_readback, long) {
        (true, _) => 0,
        (false, true) => 10,
        (false, false) => 4,
    };
    ensure!(
        fs::read_dir(out)?.count() == logs + images,
        "unexpected output set"
    );
    let rows = fs::read_to_string(out.join("frames.jsonl"))?
        .lines()
        .map(records::parse)
        .collect::<Result<Vec<_>>>()?;
    ensure!(rows.len() as u64 == number(r, "frames")?, "truncated trace");
    let mut last = 0;
    let mut draw = None;
    for (j, row) in rows.iter().enumerate() {
        let pre = number(row, "pre_us")?;
        let post = number(row, "post_us")?;
        ensure!(
            row["frame"] == j + 1
                && last <= pre
                && pre <= post
                && draw.is_none_or(|d: u64| d.checked_add(1) == row["draw"].as_u64()),
            "frame order {}",
            j + 1
        );
        draw = Some(number(row, "draw")?);
        last = post;
    }
    let mut hashes = Vec::new();
    let views = &r["views"];
    ensure!(
        views.as_array().context("views")?.len() == 4
            && number(&views[3], "generation")? > number(&views[0], "generation")?,
        "missing restart"
    );
    for (i, name) in ["before", "left", "right", "reopen"]
        .into_iter()
        .enumerate()
    {
        let v = &views[i];
        fields(
            v,
            &json!({"name":name,"eye":views[0]["eye"],"rotation":views[0]["rotation"],"planks":i.min(2),"online":true,"virtual":true,"selected":[true,true],"sdfgi":true,"vegetation_enabled":true,"v7":true,"sun_shadow":true}),
        )?;
        let frame = number(v, "frame")? as usize;
        let row = rows
            .get(frame.checked_sub(1).context("view frame")?)
            .context("view outside trace")?;
        fields(
            row,
            &json!({"phase":name,"generation":v["generation"],"meshes":v["meshes"],"gi_phase":1,"gi":true,"loaded":392,"uploaded":392,"pending":0,"virtual":true}),
        )?;
        if i == 0 || i == 3 {
            let mut waiting = false;
            let mut filling = false;
            for x in rows[..frame]
                .iter()
                .filter(|x| x["generation"] == v["generation"])
            {
                waiting |= x["gi_phase"] == 0 && x["gi"] == false;
                filling |= waiting && x["gi_phase"] == 2 && x["gi"] == true && x["fill"] == 36;
            }
            ensure!(filling, "no GI recovery");
        }
        if !no_readback {
            let faces = match i {
                0 => json!([[2, 0, 0], [2, 0, 0]]),
                1 => json!([[0, 2, 0], [2, 0, 2]]),
                _ => json!([[0, 2, 0], [0, 2, 0]]),
            };
            ensure!(v["faces"] == faces, "seam");
            let h = image(&out.join(format!("{name}.png")))?;
            ensure!(!hashes.contains(&h), "duplicate view");
            hashes.push(h);
        } else {
            ensure!(v.get("faces").is_none(), "unexpected geometry readback");
        }
    }
    let edits = r["edits"].as_array().context("edits")?;
    ensure!(edits.len() == 2, "expected two edits");
    let mut timings = Vec::new();
    for (i, e) in edits.iter().enumerate() {
        ensure!(
            number(&views[i], "frame")? < number(e, "submitted_frame")?
                && number(e, "post_frame")? < number(&views[i + 1], "frame")?
                && views[i]["meshes"] == e["meshes"]
                && views[i + 1]["meshes"] == json!([e["mesh0"]["id"], e["mesh1"]["id"]]),
            "edit/view order"
        );
        timings.push(edit(&rows, e, i, &route["steps"][i + 1])?);
    }
    let mut result =
        json!({"profile":r["profile"],"frames":rows.len(),"from_input_return":timings});
    if r["profile"] == LONG {
        result["tour"] = live_tour::verify(out, r, &rows, route, no_readback, &mut hashes)?;
    }
    result["rgb_sha256"] = json!(hashes);
    Ok((result, rows))
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    #[ignore = "requires completed EXA_LIVE_CAPTURE and EXA_LIVE_SAMPLE"]
    fn recorded_rejections() -> Result<()> {
        let sample = PathBuf::from(env::var("EXA_LIVE_SAMPLE")?);
        let input = records::parse(&fs::read_to_string(sample.join("route.json"))?)?;
        let dir = sample.join("out");
        let report = records::result(&dir)?;
        verify(&dir, &report, true, &input)?;
        assert!(verify(&dir, &report, false, &input).is_err());
        let dir = PathBuf::from(env::var("EXA_LIVE_CAPTURE")?);
        let route = records::parse(&fs::read_to_string(dir.join("route.json"))?)?;
        let out = dir.join("out");
        let r = records::result(&out)?;
        ensure!(input == route, "different routes");
        verify(&out, &r, false, &route)?;
        assert!(verify(&out, &r, true, &route).is_err());
        assert!(verify(&sample, &r, false, &route).is_err());
        let mut swapped = r.clone();
        swapped["edits"].as_array_mut().unwrap().swap(0, 1);
        assert!(verify(&out, &swapped, false, &route).is_err());
        for path in [
            "/events/5/label",
            "/views/1/faces",
            "/edits/1/mesh0/id",
            "/edits/1/far_us",
            "/edits/0/post_frame",
            "/views/3/generation",
            "/frames",
        ] {
            let mut bad = r.clone();
            *bad.pointer_mut(path).unwrap() = Value::Null;
            assert!(verify(&out, &bad, false, &route).is_err(), "{path}");
        }
        Ok(())
    }
}
