//! Offline paired D1b or single Godot daylight analysis.
#[path = "replay_pair/bench.rs"]
pub mod bench;
#[path = "compare/mod.rs"]
mod comparison;
#[path = "bench_report/events.rs"]
mod events;
#[path = "bench_report/evidence.rs"]
mod evidence;
#[path = "bench_report/resources.rs"]
mod resources;
#[path = "bench_report/stats.rs"]
mod stats;

use anyhow::{bail, ensure, Context, Result};
use comparison::records;
use evidence::{Host, Seen};
use exa_render_scene::Package;
use serde_json::{json, Value};
use std::{
    collections::HashSet,
    fs::{self, File},
    io::{BufWriter, Write},
    path::Path,
};

struct Audit<'a> {
    quality: bool,
    package: &'a Package,
    reference: &'a [Value],
    events: Vec<events::Event>,
    seen: Seen,
    details: BufWriter<File>,
}

impl Audit<'_> {
    fn process(&mut self, root: &Path, run: usize, h: Host, base: &Host) -> Result<Value> {
        let r = &h.result;
        records::check_layout(r, records::layout(&base.result)?)?;
        ensure!(r["graphics"] == base.result["graphics"], "graphics changed");
        if self.quality {
            self.seen.quality_run(&h, base)?;
        }
        let out = root.join(if h.godot {
            "no-readback/out"
        } else {
            "window/out"
        });
        let digest = self.seen.record(
            h.launch["desktop"].as_str().context("desktop")?,
            r,
            &fs::read_to_string(out.join("batches.jsonl"))?,
        )?;
        let mut samples = Vec::new();
        let count = self.reference.len();
        bench::verify_with(
            self.package,
            &out,
            r,
            &h.launch,
            h.godot,
            self.quality,
            |f, i, row| {
                let index = samples.len() % count;
                let prior = if index == 0 { None } else { samples.last() };
                let s = stats::sample(row, f, i, &self.reference[index], prior, index)?;
                samples.push(s);
                Ok(())
            },
        )?;
        let mut summaries = Vec::new();
        let passes = r["passes"].as_array().context("passes")?;
        for (n, rows) in samples.chunks(count).enumerate() {
            let next = passes
                .get(n + 1)
                .map(|p| &p["begin"])
                .unwrap_or(&r[if h.godot { "finished" } else { "drain_begin" }]);
            summaries.push(stats::pass(rows, &self.events, &passes[n], next)?);
            for s in rows {
                serde_json::to_writer(
                    &mut self.details,
                    &json!({"run":run,"host":h.identity["host"],"pass":n+1,"sample":s}),
                )?;
                writeln!(self.details)?;
            }
        }
        let resources = resources::report(h.resources.as_ref(), r, h.godot)?;
        Ok(
            json!({"identity":h.identity,"batches_sha256":digest,"primary":if h.godot {"post_draw_us"}else{"presentation.returned_us"},
            "lifecycle":stats::lifecycle(r)?,"passes":summaries,"resources":resources}),
        )
    }
}

fn main() -> Result<()> {
    let args = std::env::args().skip(1).collect::<Vec<_>>();
    let (layout, args) = exa_render_wgpu::TerrainLayout::options(&args);
    let quality = args.first().is_some_and(|flag| flag == "--godot-quality");
    ensure!(
        !quality || layout == Default::default(),
        "packed requires paired replay"
    );
    let [input, sha, plain, dest, runs @ ..] = &args[usize::from(quality)..] else {
        bail!("usage: bench_report [--godot-quality|--packed-terrain] PACKAGE SCENE_SHA256 BASELINE NEW_OUTPUT BENCH [BENCH ...]");
    };
    ensure!(
        !runs.is_empty()
            && !args[usize::from(quality)..]
                .iter()
                .any(|s| s.starts_with("--")),
        "expected benchmark paths"
    );
    let input = Path::new(input);
    let plain = Path::new(plain);
    let dest = Path::new(dest);
    let mut paths = vec![input, plain];
    let mut seen = HashSet::from([plain.canonicalize()?]);
    for root in runs {
        let path = Path::new(root);
        ensure!(
            seen.insert(path.canonicalize()?),
            "duplicate benchmark directory"
        );
        paths.push(path);
    }
    for ancestor in dest
        .parent()
        .context("output parent")?
        .canonicalize()?
        .ancestors()
    {
        for marker in [
            "run.json",
            "scene.json",
            "launch.json",
            "result.json",
            "report.json",
            "resources.json",
        ] {
            ensure!(
                !ancestor.join(marker).try_exists()?,
                "output inside existing evidence"
            );
        }
    }
    let p = Package::open_expected(input, sha)?;
    let base =
        evidence::hosts(&p, input, plain, false, quality, layout).context("baseline identity")?;
    let out = comparison::output(dest, &paths)?;
    let c = out.join("baseline");
    fs::create_dir(&c)?;
    let window = plain.join("window/out");
    comparison::verify(
        &p,
        Some(&plain.join("no-readback/out")),
        (!quality).then_some(window.as_path()),
        if quality {
            records::quality_mode("no-readback")?
        } else {
            "window"
        },
        None,
        &c,
        layout,
    )?;
    let draws = evidence::read(&c.join("draws.json"))?;
    let mut audit = Audit {
        quality,
        package: &p,
        reference: draws.as_array().context("baseline draws")?,
        events: events::derive(p.manifest())?,
        seen: Seen::default(),
        details: BufWriter::new(File::create_new(out.join("batches.jsonl"))?),
    };
    let mut results = Vec::new();
    let mut by_pass = std::collections::BTreeMap::<String, Vec<Value>>::new();
    for (n, path) in runs.iter().enumerate() {
        let root = Path::new(path);
        let mut hosts = Vec::new();
        for h in
            evidence::hosts(&p, input, root, true, quality, layout).with_context(|| path.clone())?
        {
            let reference = base
                .iter()
                .find(|b| b.godot == h.godot)
                .context("baseline host")?;
            hosts.push(
                audit
                    .process(root, n, h, reference)
                    .with_context(|| format!("{path} {}", reference.identity["host"]))?,
            );
        }
        for (position, host) in hosts.iter().enumerate() {
            let id = &host["identity"];
            for pass in host["passes"].as_array().context("pass summary")? {
                let key = format!("{}-{}", id["host"].as_str().context("host")?, pass["pass"]);
                by_pass.entry(key).or_default().push(json!({"run":n,"position":position,
                    "sampled":!id["sampling"].is_null(),"replay":pass["replay"],
                    "first":pass["first_endpoint_from_begin"],"primary":pass["totals"]["intervals"]["primary"]}));
            }
        }
        results.push(json!({"run":n,"path":root,"hosts":hosts}));
    }
    audit.details.flush()?;
    let mut report = json!({"version":"r10-d1c2-v1","passed":true,"benchmark":records::version(quality),
        "package":input,"fingerprint":p.fingerprint(),"geometry_sha256":p.manifest().geometry_sha256,
        "baseline":plain,"baseline_hosts":base.iter().map(|h|json!({"identity":h.identity,"graphics":h.result["graphics"]})).collect::<Vec<_>>(),
        "unit":"us","quantile":"nearest_rank","resource_alignment":"per_host_v2","runs":results,"by_host_pass":by_pass});
    if let Some(marker) = base.iter().find_map(|h| h.result.get("terrain_layout")) {
        report["terrain_layout"] = marker.clone();
    }
    if quality {
        report["version"] = json!("r10-d2b2-v1");
        report["profile"] = json!(records::PROFILE);
        report["paired"] = json!(false);
    }
    let mut file = BufWriter::new(File::create_new(out.join("report.json"))?);
    serde_json::to_writer_pretty(&mut file, &report)?;
    file.flush()?;
    println!(
        "{} {} benchmarks verified in {}",
        runs.len(),
        if quality { "Godot daylight" } else { "paired" },
        out.display()
    );
    Ok(())
}
