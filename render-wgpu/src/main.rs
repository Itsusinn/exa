mod gpu;
mod handoff;
mod offscreen;
mod probes;
mod reference;
mod scene;

use anyhow::{bail, ensure, Context, Result};
use exa_render_scene::Package;
use exa_render_wgpu::Samples;
use gpu::{Gpu, Mesh, Renderer};
use offscreen::Offscreen;
use scene::Scene;
use serde_json::{json, Value};
use std::{
    fs::{self, File},
    io::{BufWriter, Write},
    path::{Path, PathBuf},
    sync::mpsc,
    time::Instant,
};

fn main() -> Result<()> {
    let start = Instant::now();
    let args = std::env::args_os().skip(1).collect::<Vec<_>>();
    let [dir, expected, out, mode] = &args[..] else {
        bail!("usage: exa-render-wgpu PACKAGE SCENE_SHA256 NEW_OUTPUT capture|no-readback|probe");
    };
    let probe = mode == "probe";
    let capture = match mode.to_str() {
        Some("capture" | "probe") => true,
        Some("no-readback") => false,
        _ => bail!("unknown mode"),
    };
    let package = Package::open_expected(dir, expected.to_str().context("invalid fingerprint")?)?;
    let load_us = start.elapsed().as_micros();
    let output = new_output(Path::new(out))?;
    let gpu = pollster::block_on(Gpu::open())?;
    let mut result = replay(start, &gpu, &package, capture, probe, &output)?;
    gpu.check()?;
    result["load_us"] = json!(load_us);
    result["mode"] = json!(mode.to_str());
    result["passed"] = json!(true);
    serde_json::to_writer_pretty(File::create_new(output.join("result.json"))?, &result)?;
    println!(
        "completed {} batches, {} GPU callbacks",
        result["batches"], result["gpu_completed"]
    );
    Ok(())
}

fn new_output(path: &Path) -> Result<PathBuf> {
    let target = Path::new(env!("CARGO_MANIFEST_DIR"))
        .join("../target")
        .canonicalize()?;
    let parent = path
        .parent()
        .context("output needs parent")?
        .canonicalize()?;
    ensure!(
        parent.starts_with(&target),
        "output outside workspace target"
    );
    let output = parent.join(path.file_name().context("missing output name")?);
    fs::create_dir(&output)?;
    Ok(output)
}

fn replay(
    start: Instant,
    gpu: &Gpu,
    package: &Package,
    capture: bool,
    probe: bool,
    output: &Path,
) -> Result<Value> {
    let m = package.manifest();
    let now = move || start.elapsed().as_micros() as u64;
    let target = Offscreen::new(gpu, m.viewport, capture, probe)?;
    let renderer = Renderer::new(gpu, gpu::COLOR, probe)?;
    let mut checks = probe
        .then(|| probes::Checks::new(package, output))
        .transpose()?;
    let mut scene = Scene::default();
    let mut samples = Samples::default();
    let mut images = Vec::new();
    let mut rows = Vec::new();
    let (done, completed) = mpsc::channel();
    let mut uploads = 0;
    let mut empty = 0;
    let mut triangles = 0;
    let mut released = 0;
    let mut gallery_instances = 0;

    for f in &m.frames {
        for (i, b) in f.batches.iter().enumerate() {
            let start_us = now();
            let last = i + 1 == f.batches.len();
            let pending = b
                .upload
                .iter()
                .map(|&id| {
                    Mesh::upload(gpu, &renderer, package, id)
                        .with_context(|| format!("upload {}.{i} id {id}", f.tick))
                })
                .collect::<Result<Vec<_>>>()?;
            let upload = pending.iter().map(|m| m.id).collect::<Vec<_>>();
            let upload_triangles: usize = pending.iter().map(Mesh::triangles).sum();
            ensure!(
                b.accepts(&upload) && upload == b.upload && upload_triangles == b.upload_triangles
            );
            uploads += upload.len();
            empty += pending.iter().filter(|m| m.instances == 0).count();
            triangles += upload_triangles;
            let ready_us = now();
            let release = scene.publish(gpu, &renderer, package, f, b, pending)?;
            ensure!(release == b.release);
            released += release.len();
            let published_us = now();
            let (audit, selected) = scene
                .audit(f, b, last)
                .with_context(|| format!("audit {}.{i}", f.tick))?;
            gallery_instances += audit.gallery_instances;
            let sample = capture && samples.observe(&f.name, f.center, last, audit.coverage.roots);
            let checked_us = now();

            let mut encoder = gpu.device.create_command_encoder(&Default::default());
            let pre_draw_us = now();
            let draws = renderer.draw(
                &mut encoder,
                &target.color,
                &target.depth,
                target.tag.as_ref(),
                &selected,
            );
            ensure!(
                draws.primitives == audit.visible_triangles
                    && draws.objects == audit.visible_objects
            );
            ensure!(draws
                .ids
                .iter()
                .copied()
                .eq(selected.iter().filter(|m| m.instances > 0).map(|m| m.id)));
            ensure!(!last || f.gate.is_none() || draws.primitives > 0);
            let encoded_us = now();
            let buffer = (sample || probe)
                .then(|| target.copy(gpu, &mut encoder))
                .transpose()?;
            let commands = encoder.finish();
            gpu.check()?;
            let submit_us = now();
            gpu.queue
                .submit([commands])
                .context("Vulkan submission failed")?;
            let post_draw_us = now();
            let index = rows.len();
            let tx = done.clone();
            gpu.queue.on_submitted_work_done(move || {
                let _ = tx.send((index, now()));
            });
            gpu.check()?;
            let png = if let Some(buffer) = buffer {
                let name = format!("{:03}-{i:02}-{}.png", f.tick, f.name);
                let pixels = offscreen::read(gpu, buffer)?;
                if let Some(c) = &mut checks {
                    c.inspect(f, i, f, &pixels, sample, None)
                        .with_context(|| format!("probe {}.{i}", f.tick))?;
                    if last && matches!(f.name.as_str(), "targets" | "mine" | "reconnected") {
                        let fixed = m
                            .frames
                            .iter()
                            .find(|v| v.name == "targets")
                            .context("edit pose")?;
                        renderer.publish_camera(gpu, package, fixed);
                        let mut enc = gpu.device.create_command_encoder(&Default::default());
                        let extra = renderer.draw(
                            &mut enc,
                            &target.color,
                            &target.depth,
                            target.tag.as_ref(),
                            &selected,
                        );
                        ensure!(extra.ids == draws.ids && extra.primitives == draws.primitives);
                        let copy = target.copy(gpu, &mut enc)?;
                        gpu.queue
                            .submit([enc.finish()])
                            .context("edit submission")?;
                        let fixed_pixels = offscreen::read(gpu, copy)?;
                        c.fixed(f, i, fixed, &fixed_pixels)?;
                    }
                }
                if sample {
                    let [w, h] = m.viewport;
                    let color = &pixels[..(w * h * 4) as usize];
                    ensure!(
                        color.as_chunks::<4>().0.iter().any(|p| p != &color[..4]),
                        "uniform capture"
                    );
                    images.push((name.clone(), color.to_vec()));
                    Some(name)
                } else {
                    None
                }
            } else {
                None
            };
            let end_us = now();

            let mut row = serde_json::to_value(audit)?;
            let header = json!({
                "tick":f.tick,"batch":i,"session":f.session,"last":last,"name":f.name,"center":f.center,
                "eye":f.eye,"yaw":f.yaw,"pitch":f.pitch,"cut":f.cut,"sim_tick":f.sim_tick,"logical_ms":f.logical_ms,
                "epoch":f.replay_epoch,"network_epoch":f.network_epoch,"gate":f.gate,"edit":f.edit,"plan":b.coverage,
                "upload":upload,"upload_triangles":upload_triangles,"fallback":b.fallback,"release":release,
                "start_us":start_us,"ready_us":ready_us,"published_us":published_us,"checked_us":checked_us,
                "pre_draw_us":pre_draw_us,"encoded_us":encoded_us,"submit_us":submit_us,"post_draw_us":post_draw_us,
                "end_us":end_us,"draw_frame":index+1,"draw_calls":draws.calls,"primitives":draws.primitives,"submitted":draws.ids,
            });
            if let Value::Object(fields) = header {
                row.as_object_mut().context("audit object")?.extend(fields);
            }
            if let Some(name) = png {
                row["png"] = json!(name);
            }
            rows.push(row);
        }
    }
    let close = scene.close(&m.close)?;
    ensure!(uploads == released + close.len() && uploads == m.resources.len());
    let drain_start_us = now();
    gpu.drain()?;
    let drained_us = now();
    let mut callbacks = 0;
    for (index, stamp) in completed.try_iter() {
        let row = &mut rows[index];
        ensure!(
            row.get("gpu_done_us").is_none()
                && stamp >= row["post_draw_us"].as_u64().context("submission time")?
        );
        row["gpu_done_us"] = json!(stamp);
        callbacks += 1;
    }
    ensure!(callbacks == rows.len(), "missing GPU completions");

    let mut log = BufWriter::new(File::create_new(output.join("batches.jsonl"))?);
    for row in &rows {
        serde_json::to_writer(&mut log, row)?;
        writeln!(log)?;
    }
    log.flush()?;
    for (name, pixels) in &images {
        offscreen::save(&output.join(name), m.viewport, pixels)?;
    }
    let mut graphics = gpu.info.clone();
    graphics["viewport"] = json!(m.viewport);
    graphics["fov"] = json!(m.frames[0].fov_y_deg);
    graphics["near"] = json!(m.clip[0]);
    graphics["far"] = json!(m.clip[1]);
    let mut summary = json!({
        "fingerprint":package.fingerprint(),"geometry_sha256":m.geometry_sha256,"graphics":graphics,
        "steps":m.frames.len(),"batches":rows.len(),"gpu_completed":callbacks,"captures":images.len(),
        "uploads":uploads,"empty":empty,"upload_triangles":triangles,"gallery_instances":gallery_instances,
        "released":released,"close":close,"remaining_ids":0,"remaining_objects":0,
        "drain_start_us":drain_start_us,"drained_us":drained_us,"elapsed_ms":drained_us/1000,
    });
    if let Some(checks) = checks {
        summary["probes"] = checks.finish()?;
    }
    Ok(summary)
}
