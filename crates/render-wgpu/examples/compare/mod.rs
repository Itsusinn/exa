//! CPU-only audit of one or both completed replays against an externally pinned package.
mod audit;
mod images;
pub mod records;
pub mod window;

use anyhow::{ensure, Context, Result};
use exa_render_scene::Package;
use records::{fields, number, Log};
use serde_json::{json, Value};
use std::{
    collections::BTreeSet,
    fs::{self, File},
    path::{Path, PathBuf},
};

pub fn inventory(dir: &Path, expected: &BTreeSet<String>) -> Result<()> {
    let mut remaining = expected.clone();
    for entry in fs::read_dir(dir)? {
        let entry = entry?;
        let path = entry.path();
        let name = entry
            .file_name()
            .into_string()
            .map_err(|_| anyhow::anyhow!("invalid filename"))?;
        ensure!(
            remaining.remove(&name) && entry.file_type()?.is_file() && entry.metadata()?.len() > 0,
            "unexpected, linked or empty file {}",
            path.display()
        );
    }
    ensure!(
        remaining.is_empty(),
        "missing files in {}: {remaining:?}",
        dir.display()
    );
    Ok(())
}

pub fn output(path: &Path, inputs: &[&Path]) -> Result<PathBuf> {
    let target = Path::new(env!("CARGO_MANIFEST_DIR"))
        .join("../../target")
        .canonicalize()?;
    let parent = path.parent().context("output parent")?.canonicalize()?;
    ensure!(
        parent.starts_with(target),
        "output outside workspace target"
    );
    for dir in inputs {
        ensure!(
            !parent.starts_with(dir.canonicalize()?),
            "output inside evidence"
        );
    }
    let dest = parent.join(path.file_name().context("output directory name")?);
    fs::create_dir(&dest)?;
    Ok(dest)
}

pub fn verify(
    p: &Package,
    gd: Option<&Path>,
    wg: Option<&Path>,
    mode: &str,
    b4_log: Option<&Path>,
    out: &Path,
    expected: exa_render_wgpu::TerrainLayout,
) -> Result<()> {
    let mut report = json!({"passed":false,"fingerprint":p.fingerprint(),"geometry_sha256":p.manifest().geometry_sha256,
        "godot":gd,"wgpu":wg,"mode":mode,"viewport":p.manifest().viewport,"thresholds":images::thresholds(),"frames":[],"b4_log":b4_log,
        "paired":gd.is_some() && wg.is_some()});
    let mode = if let Some(base) = mode.strip_prefix("quality-") {
        ensure!(
            records::quality_mode(base)? == mode
                && gd.is_some()
                && wg.is_none()
                && b4_log.is_none(),
            "quality requires Godot alone"
        );
        report["profile"] = json!(records::PROFILE);
        report["thresholds"] = Value::Null;
        base
    } else {
        mode
    };
    let result = run(p, gd, wg, mode, b4_log, out, &mut report).and_then(|()| {
        ensure!(
            records::layout(&report)?.unwrap_or_default() == expected,
            "wrong terrain layout"
        );
        Ok(())
    });
    if let Err(e) = &result {
        report["error"] = json!(format!("{e:#}"));
    } else {
        report["passed"] = json!(true);
    }
    serde_json::to_writer_pretty(File::create_new(out.join("comparison.json"))?, &report)?;
    println!(
        "{}: passed={}, frames={}",
        out.display(),
        report["passed"],
        report["frames"].as_array().unwrap().len()
    );
    result
}

fn run(
    p: &Package,
    gd: Option<&Path>,
    wg: Option<&Path>,
    mode: &str,
    b4_log: Option<&Path>,
    out: &Path,
    report: &mut Value,
) -> Result<()> {
    let m = p.manifest();
    let quality = report.get("profile").is_some();
    let probe = mode == "probe";
    let capture = matches!(mode, "capture" | "probe");
    let window = matches!(mode, "window" | "window-check");
    let g = gd
        .map(records::result)
        .transpose()
        .context("Godot result")?;
    let w = wg.map(records::result).transpose().context("wgpu result")?;
    for (host, dir, r, expected) in [
        (
            "Godot",
            gd,
            g.as_ref(),
            if capture { "capture" } else { "no-readback" },
        ),
        ("wgpu", wg, w.as_ref(), mode),
    ] {
        let Some(r) = r else { continue };
        ensure!(
            r.get("benchmark").is_none(),
            "benchmark records require a separate audit"
        );
        fields(
            r,
            &json!({"fingerprint":p.fingerprint(),"geometry_sha256":m.geometry_sha256,
            "mode":expected,"passed":true,"remaining_ids":0,"remaining_objects":0,"close":m.close}),
        )
        .with_context(|| format!("{host} {expected} result"))?;
        ensure!(number(r, "load_us")? > 0, "invalid load time");
        if host == "Godot" {
            fields(r, &json!({"error":""}))?;
            records::check_layout(r, None)?;
            records::godot(r, m, quality)?;
            if quality {
                report["graphics"] = r["graphics"].clone();
                report["material_uploads"] = r["material_uploads"].clone();
            }
        } else {
            if let Some(layout) = records::layout(r)? {
                report["terrain_layout"] = json!(layout);
            }
            records::profile(r, false)?;
            records::graphics(&r["graphics"], m, b4_log, window)?;
        }
        let adapter = &r["graphics"]["adapter"];
        if window || quality {
            if !capture {
                window::no_readback(r)?;
            }
            if let Some(expected) = std::env::var_os("EXA_R10_ADAPTER") {
                ensure!(
                    adapter.as_str() == expected.to_str(),
                    "unexpected EXA_R10_ADAPTER"
                );
            }
        }
        ensure!(
            report["adapter"].is_null() || report["adapter"] == *adapter,
            "GPU adapter mismatch"
        );
        report["adapter"] = adapter.clone();
        if window || gd.is_none() || wg.is_none() {
            records::process(dir.context("host directory")?, r, host == "Godot")?;
        }
        ensure!(
            window && host == "wgpu"
                || (r.get("window").is_none() && r.get("diagnostics").is_none()),
            "unexpected window evidence"
        );
    }
    let mut surface = if window {
        Some(window::Surface::new(
            w.as_ref().context("missing window")?,
            m.viewport,
            mode == "window-check",
        )?)
    } else {
        None
    };
    let mut a = audit::Audit::new(wg.filter(|_| probe), quality)?;
    let open = |d| Log::open(d, "batches.jsonl");
    let mut left = gd.map(open).transpose()?;
    let mut right = wg.map(open).transpose()?;
    for f in &m.frames {
        for i in 0..f.batches.len() {
            let key = || format!("session {} tick {} batch {i}", f.session, f.tick);
            let l = left
                .as_mut()
                .map(Log::next)
                .transpose()
                .context("Godot")
                .with_context(key)?;
            let r = right
                .as_mut()
                .map(Log::next)
                .transpose()
                .context("wgpu")
                .with_context(key)?;
            for (row, summary, present) in [(&l, &g, false), (&r, &w, window)] {
                if let (Some(row), Some(summary)) = (row, summary) {
                    records::check_layout(row, records::layout(summary)?)?;
                    ensure!(row.get("pass").is_none(), "unexpected benchmark row");
                    ensure!(
                        number(row, "start_us")? >= number(summary, "load_us")?,
                        "batch before load"
                    );
                    ensure!(
                        row.get("presentation").is_some() == present,
                        "unexpected or missing presentation"
                    );
                    if window || (quality && !capture) {
                        window::no_readback(row)?;
                    }
                }
            }
            if let Some(w) = &r {
                records::profile(w, false)?;
            }
            a.batch(p, f, i, l.as_ref(), r.as_ref(), capture)
                .with_context(key)?;
            if let Some(s) = &mut surface {
                s.batch(r.as_ref().context("missing wgpu row")?)
                    .with_context(key)?;
            }
        }
    }
    for log in [left, right].into_iter().flatten() {
        log.finish()?;
    }
    report["verified"] = a.finish(p, g.as_ref(), w.as_ref())?;
    report["first_batch"] = a.draws.first().context("no batches")?.clone();
    report["last_batch"] = a.draws.last().context("no batches")?.clone();
    let sum = |host: &str, k: &str| {
        a.draws
            .iter()
            .map(|v| v[host][k].as_u64().unwrap())
            .sum::<u64>()
    };
    if gd.is_some() {
        report["godot_viewport"] = json!({"calls":sum("godot_viewport","calls"),"primitives":sum("godot_viewport","primitives")});
    }
    if quality {
        let calls = sum("godot_viewport", "shadow_calls");
        ensure!(calls > 0, "no shadow draws");
        report["shadows"] =
            json!({"calls":calls,"primitives":sum("godot_viewport","shadow_primitives")});
    }
    if wg.is_some() {
        report["wgpu_submission"] = json!({"calls":sum("wgpu_submission","calls"),"triangles":sum("wgpu_submission","triangles")});
    }
    serde_json::to_writer_pretty(File::create_new(out.join("draws.json"))?, &a.draws)?;
    let mut files = BTreeSet::from(["result.json".to_owned(), "batches.jsonl".to_owned()]);
    for s in &a.samples {
        ensure!(files.insert(s.name.clone()), "duplicate sample");
    }
    if let Some(dir) = gd {
        inventory(dir, &files)?;
    }
    files.extend(a.extra_files);
    if let Some(s) = &surface {
        files.extend(s.images());
    }
    if let Some(dir) = wg {
        inventory(dir, &files)?;
        for name in files.iter().filter(|n| n.ends_with(".bin")) {
            let [width, height] = m.viewport;
            ensure!(
                fs::metadata(dir.join(name))?.len() == u64::from(width) * u64::from(height) * 12,
                "invalid probe planes {name}"
            );
        }
        if let Some(s) = surface {
            report["window"] = s.finish(p, dir)?;
        }
    }
    ensure!(capture != a.samples.is_empty(), "invalid sample count");
    let mut failures = 0;
    for s in a.samples {
        let mut stats = if let (Some(dir), Some(godot)) = (wg, gd) {
            images::compare(godot, dir, out, &s.name, m.viewport, s.full, probe)
                .with_context(|| s.name.clone())?
        } else {
            images::decode(
                &fs::read(gd.or(wg).context("missing capture")?.join(&s.name))?,
                m.viewport,
                wg.is_some(),
            )?;
            json!({"passed":true,"decoded":true})
        };
        failures += usize::from(stats["passed"] != true);
        stats["key"] = s.key;
        stats["png"] = json!(s.name);
        report["frames"]
            .as_array_mut()
            .context("frames")?
            .push(stats);
    }
    report["failed_frames"] = json!(failures);
    ensure!(failures == 0, "{failures} frames exceed fixed thresholds");
    Ok(())
}
#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn missing_unlisted_or_empty_evidence_is_rejected() {
        let dir = Path::new(env!("CARGO_MANIFEST_DIR"))
            .join("../../target")
            .join(format!(
                "compare-test-{}-{}",
                std::process::id(),
                std::time::SystemTime::now()
                    .duration_since(std::time::UNIX_EPOCH)
                    .unwrap()
                    .as_nanos()
            ));
        fs::create_dir_all(&dir).unwrap();
        let files = BTreeSet::from(["expected.png".to_owned()]);
        assert!(inventory(&dir, &files).is_err());
        let file = dir.join("expected.png");
        File::create_new(&file).unwrap();
        assert!(inventory(&dir, &files).is_err());
        fs::write(&file, b"nonempty").unwrap();
        inventory(&dir, &files).unwrap();
        assert!(inventory(&dir, &BTreeSet::new()).is_err());
        fs::remove_file(file).unwrap();
        fs::remove_dir(dir).unwrap();
    }
}
