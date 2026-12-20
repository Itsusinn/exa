//! CPU-only comparison of two completed replays against an externally pinned package.
#[path = "compare/audit.rs"]
mod audit;
#[path = "compare/images.rs"]
mod images;
#[path = "compare/records.rs"]
mod records;

use anyhow::{bail, ensure, Context, Result};
use exa_render_scene::Package;
use records::{fields, number, Log};
use serde_json::{json, Value};
use std::{
    collections::BTreeSet,
    fs::{self, File},
    path::{Path, PathBuf},
};

fn inventory(dir: &Path, expected: &BTreeSet<String>) -> Result<()> {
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

fn output(path: &Path, inputs: &[&Path]) -> Result<PathBuf> {
    let target = Path::new(env!("CARGO_MANIFEST_DIR"))
        .join("../target")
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

fn run(
    p: &Package,
    gd: &Path,
    wg: &Path,
    mode: &str,
    b4_log: Option<&Path>,
    out: &Path,
    report: &mut Value,
) -> Result<()> {
    let m = p.manifest();
    let probe = mode == "probe";
    let capture = mode != "no-readback";
    let g = records::result(gd).context("Godot result")?;
    let w = records::result(wg).context("wgpu result")?;
    for (host, r, expected) in [
        ("Godot", &g, if probe { "capture" } else { mode }),
        ("wgpu", &w, mode),
    ] {
        fields(
            r,
            &json!({"fingerprint":p.fingerprint(),"geometry_sha256":m.geometry_sha256,
            "mode":expected,"passed":true,"remaining_ids":0,"remaining_objects":0,"close":m.close}),
        )
        .with_context(|| format!("{host} {expected} result"))?;
        ensure!(number(r, "load_us")? > 0, "invalid load time");
    }
    fields(&g, &json!({"error":""}))?;
    records::graphics(&g["graphics"], &w["graphics"], m, b4_log)?;
    report["adapter"] = g["graphics"]["adapter"].clone();
    let mut a = audit::Audit::new(probe.then_some(wg))?;
    let mut left = Log::open(gd, "batches.jsonl")?;
    let mut right = Log::open(wg, "batches.jsonl")?;
    for f in &m.frames {
        for i in 0..f.batches.len() {
            let key = || format!("session {} tick {} batch {i}", f.session, f.tick);
            let l = left.next().context("Godot").with_context(key)?;
            let r = right.next().context("wgpu").with_context(key)?;
            if a.draws.is_empty() {
                ensure!(
                    number(&l, "start_us")? >= number(&g, "load_us")?
                        && number(&r, "start_us")? >= number(&w, "load_us")?,
                    "batch before package load"
                );
            }
            a.batch(p, f, i, &l, &r, capture).with_context(key)?;
        }
    }
    left.finish()?;
    right.finish()?;
    report["verified"] = a.finish(p, &g, &w)?;
    report["first_batch"] = a.draws.first().context("no batches")?.clone();
    report["last_batch"] = a.draws.last().context("no batches")?.clone();
    let sum = |host: &str, k: &str| {
        a.draws
            .iter()
            .map(|v| v[host][k].as_u64().unwrap())
            .sum::<u64>()
    };
    report["godot_viewport"] = json!({"calls":sum("godot_viewport","calls"),"primitives":sum("godot_viewport","primitives")});
    report["wgpu_submission"] = json!({"calls":sum("wgpu_submission","calls"),"triangles":sum("wgpu_submission","triangles")});
    serde_json::to_writer_pretty(File::create_new(out.join("draws.json"))?, &a.draws)?;
    let mut files = BTreeSet::from(["result.json".to_owned(), "batches.jsonl".to_owned()]);
    for s in &a.samples {
        ensure!(files.insert(s.name.clone()), "duplicate sample");
    }
    inventory(gd, &files)?;
    files.extend(a.extra_files);
    inventory(wg, &files)?;
    for name in files.iter().filter(|n| n.ends_with(".bin")) {
        let [width, height] = m.viewport;
        ensure!(
            fs::metadata(wg.join(name))?.len() == u64::from(width) * u64::from(height) * 12,
            "invalid probe planes {name}"
        );
    }
    ensure!(capture != a.samples.is_empty(), "invalid sample count");
    let mut failures = 0;
    for s in a.samples {
        let mut stats = images::compare(gd, wg, out, &s.name, m.viewport, s.full, probe)
            .with_context(|| s.name.clone())?;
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

fn main() -> Result<()> {
    let args = std::env::args().skip(1).collect::<Vec<_>>();
    let [dir, sha, gd, wg, mode, dest, extra @ ..] = args.as_slice() else {
        bail!("usage: compare PACKAGE SCENE_SHA256 GODOT_OUT WGPU_OUT capture|no-readback|probe NEW_OUTPUT [--b4-log STDOUT_LOG]");
    };
    let b4_log = match extra {
        [] => None,
        [flag, file] if flag == "--b4-log" && mode != "probe" => Some(Path::new(file)),
        _ => bail!("unexpected arguments"),
    };
    ensure!(
        matches!(mode.as_str(), "capture" | "no-readback" | "probe"),
        "invalid mode"
    );
    let p = Package::open_expected(dir, sha)?;
    let out = output(
        Path::new(dest),
        &[Path::new(dir), Path::new(gd), Path::new(wg)],
    )?;
    let mut report = json!({"passed":false,"fingerprint":p.fingerprint(),"geometry_sha256":p.manifest().geometry_sha256,
        "godot":gd,"wgpu":wg,"mode":mode,"viewport":p.manifest().viewport,"thresholds":images::thresholds(),"frames":[]});
    report["b4_log"] = json!(b4_log);
    let result = run(
        &p,
        Path::new(gd),
        Path::new(wg),
        mode,
        b4_log,
        &out,
        &mut report,
    );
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

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn missing_unlisted_or_empty_evidence_is_rejected() {
        let dir = Path::new(env!("CARGO_MANIFEST_DIR"))
            .join("../target")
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
