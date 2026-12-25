use super::{local, records, sha256, ADAPTER};
use anyhow::{bail, ensure, Context, Result};
use records::{fields, number};
use serde_json::{json, Value};
use std::{fs, io::Cursor, path::Path};

const RESIZED: [u32; 2] = [961, 601];

#[cfg(test)]
#[path = "evidence.rs"]
mod tests;

fn size(frame: &Value) -> Result<[u32; 2]> {
    let dims: [u32; 2] = serde_json::from_value(frame["size"].clone())?;
    ensure!(
        dims.iter().all(|v| (1..=8192).contains(v)),
        "invalid window size"
    );
    Ok(dims)
}

fn horizontal(a: &Value, b: &Value) -> Result<f64> {
    let [x, _, z] = serde_json::from_value::<[f64; 3]>(a.clone())?;
    let [u, _, v] = serde_json::from_value::<[f64; 3]>(b.clone())?;
    Ok((x - u).hypot(z - v))
}

// Virtual inputs follow presentation. Split frames at inputs to check capture and position.
fn timeline(log: &[Value], result: &Value, report: &Value) -> Result<Value> {
    let pid = number(report, "pid")?;
    ensure!(pid > 0 && pid <= u32::MAX as u64);
    fields(
        report,
        &json!({"window_pid":pid,"exit":0,"window_exit":0,"timeout":false}),
    )?;
    let desktop = report["desktop"].as_str().context("desktop name")?;
    let mut previous = 0;
    let mut rows = Vec::new();
    let mut os = Vec::new();
    let mut markers = Vec::new();
    let mut frames = Vec::new();
    for row in log {
        let us = number(row, "us")?;
        ensure!(
            (previous..90_000_000).contains(&us),
            "invalid event timestamp"
        );
        previous = us;
        let f = &row["data"];
        if f.as_object().is_some_and(|m| m.len() == 1)
            && (f["os_focus"].is_boolean()
                || f["os_dpi"].is_number()
                || serde_json::from_value::<[u32; 2]>(f["os_size"].clone()).is_ok())
        {
            os.push(row);
            continue;
        }
        let i = rows.len();
        rows.push(row);
        if f.get("present").is_none() {
            markers.push((i, f));
            continue;
        }
        ensure!(
            number(f, "present")? == frames.len() as u64 + 1,
            "presentation sequence gap"
        );
        size(f)?;
        ensure!(f["dpi"].as_f64().is_some_and(|v| v > 0.));
        frames.push((i, f));
    }
    let [(0, start), (1, gpu), (turn, input), (blur, focus), (resize, request), (end, done)] =
        markers[..]
    else {
        bail!("missing, duplicate or out-of-order validation event")
    };
    ensure!(
        turn > 2
            && blur > turn + 1
            && resize > blur + 1
            && end > resize + 1
            && end + 1 == rows.len()
            && result == done,
        "missing stage frame or mismatched exit report"
    );
    fields(
        start,
        &json!({"pid":pid,"desktop":desktop,"input":"virtual"}),
    )?;
    fields(
        gpu,
        &json!({"adapter":ADAPTER,"backend":"Vulkan","kind":"DiscreteGpu"}),
    )?;
    fields(
        done,
        &json!({"passed":true,"controller":"Exited","desktop":desktop,
            "presented":frames.len(),"system_input":false,"scanout_verified":false,
            "readbacks":["before.png","after.png"]}),
    )?;
    let last_frame_ms = number(rows[end - 1], "us")? / 1000;
    ensure!((last_frame_ms..=previous / 1000).contains(&number(done, "elapsed_ms")?));
    let before = &rows[turn - 1]["data"];
    let moved = &rows[blur - 1]["data"];
    let after = &rows[end - 1]["data"];
    fields(
        input,
        &json!({"virtual":"focus-left-motion-W","first_click_dispatch":false,"from":before["body"]}),
    )?;
    fields(
        focus,
        &json!({"virtual":"blur-focus-left","restored_free":true,"at":moved["body"]}),
    )?;
    let distance = horizontal(&before["body"], &moved["body"])?;
    ensure!(
        distance > 0.2 && horizontal(&before["eye"], &after["eye"])? > 0.2,
        "player or camera did not move"
    );
    for key in ["yaw", "pitch"] {
        let initial = before[key].as_f64().context("initial view")?;
        ensure!(
            input[key].as_f64().context("turn")? != initial,
            "no change in {key}"
        );
    }
    ensure!(
        number(request, "stationary_ms")? >= 180
            && number(rows[resize], "us")? - number(rows[blur], "us")? >= 180_000,
        "insufficient stationary time after focus loss"
    );
    ensure!(
        size(before)? == [1280, 800]
            && request["request_size"] == json!(RESIZED)
            && size(after)? == RESIZED,
        "window size did not change"
    );
    for (i, f) in frames {
        let shot = i == turn - 1 || i == end - 1;
        ensure!(f["readback"] == shot, "readback frame mismatch");
        if shot {
            fields(f, &json!({"near":128,"columns":16,"pending":0}))?;
            ensure!(number(f, "solid")? > 0, "near terrain was not drawn");
        }
        let captured = (turn..resize).contains(&i);
        let expected = if captured { "Captured" } else { "Free" };
        ensure!(
            f["capture"] == expected,
            "incorrect capture state on line {i}"
        );
        if i > turn {
            ensure!(f["yaw"] == input["yaw"] && f["pitch"] == input["pitch"]);
        }
        if i > blur {
            ensure!(
                horizontal(&moved["body"], &f["body"])? < 1e-5,
                "key state leaked after focus loss"
            );
        }
    }
    Ok(
        json!({"gpu":gpu,"os_events":os,"before":before,"moved":moved,"after":after,
        "horizontal_m":distance,"stationary_ms":request["stationary_ms"]}),
    )
}

pub(super) fn pixels(bytes: &[u8], [w, h]: [u32; 2]) -> Result<Vec<u8>> {
    let mut stream = Cursor::new(bytes);
    let mut reader = png::Decoder::new(&mut stream).read_info()?;
    let info = reader.info();
    ensure!(
        (info.width, info.height) == (w, h)
            && info.color_type == png::ColorType::Rgba
            && info.bit_depth == png::BitDepth::Eight
            && info.animation_control.is_none()
            && info.srgb.is_some(),
        "invalid screenshot format or dimensions"
    );
    let mut rgba = vec![0; w as usize * h as usize * 4];
    reader.next_frame(&mut rgba)?;
    reader.finish()?;
    drop(reader);
    ensure!(
        stream.position() == bytes.len() as u64,
        "trailing screenshot data"
    );
    let colors = rgba.as_chunks::<4>().0;
    ensure!(
        colors.iter().all(|p| p[3] == 255) && colors.iter().any(|p| p[..3] != rgba[..3]),
        "blank or transparent screenshot"
    );
    Ok(rgba)
}

// Compare RGB at aligned pixel centres so resizing and PNG encoding do not count as motion.
fn changes(a: &[u8], b: &[u8], [w, h]: [u32; 2], [u, v]: [u32; 2]) -> Result<usize> {
    let mut changed = 0;
    for y in 0..v {
        let row = (2 * y + 1) * h / (2 * v);
        for x in 0..u {
            let col = (2 * x + 1) * w / (2 * u);
            let i = ((row * w + col) * 4) as usize;
            let j = ((y * u + x) * 4) as usize;
            if (0..3).any(|k| a[i + k].abs_diff(b[j + k]) > 16) {
                changed += 1;
            }
        }
    }
    ensure!(
        changed > (u * v) as usize / 100,
        "less than 1% of pixels changed"
    );
    Ok(changed)
}

pub(super) fn verify(dir: &Path, report: &mut Value) -> Result<()> {
    let out = dir.join("out");
    local(&out)?;
    let files = ["events.jsonl", "result.json", "before.png", "after.png"];
    crate::comparison::inventory(&out, &files.map(String::from).into())?;
    for name in files {
        local(&out.join(name))?;
    }
    let log = fs::read_to_string(out.join("events.jsonl"))?;
    let rows = log
        .lines()
        .map(records::parse)
        .collect::<Result<Vec<_>>>()?;
    let result = fs::read_to_string(out.join("result.json"))?;
    let mut audit = timeline(&rows, &records::parse(&result)?, report)?;
    let before = fs::read(out.join("before.png"))?;
    let after = fs::read(out.join("after.png"))?;
    let a = size(&audit["before"])?;
    let b = size(&audit["after"])?;
    let changed = changes(&pixels(&before, a)?, &pixels(&after, b)?, a, b)?;
    audit["changed_pixels"] = json!(changed);
    report["audit"] = audit;
    report["sha256"] = json!({
        "events.jsonl":sha256(log.as_bytes()), "result.json":sha256(result.as_bytes()),
        "before.png":sha256(&before), "after.png":sha256(&after),
        "stdout.log":sha256(&fs::read(dir.join("stdout.log"))?)
    });
    Ok(())
}
