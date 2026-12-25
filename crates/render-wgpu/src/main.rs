mod bench;
mod gpu;
mod handoff;
mod offscreen;
mod probes;
mod reference;
mod scene;
#[cfg(all(windows, feature = "window"))]
mod window;

use anyhow::{bail, ensure, Context, Result};
use exa_render_scene::Package;
use exa_render_wgpu::{Samples, TerrainLayout};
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
    let startup = bench::anchor(start);
    let args = std::env::args_os().skip(1).collect::<Vec<_>>();
    let [dir, expected, out, mode, options @ ..] = &args[..] else {
        bail!("usage: exa-render-wgpu PACKAGE SCENE_SHA256 NEW_OUTPUT capture|no-readback|probe|window|window-check [--packed-terrain]");
    };
    let (layout, options) = match options {
        [flag, rest @ ..] if flag == TerrainLayout::FLAG => (TerrainLayout::Packed, rest),
        _ => (TerrainLayout::Split, options),
    };
    let bench = matches!(options,[flag] if flag == "--bench-v1" && mode == "window");
    ensure!(
        options.is_empty() || bench,
        "benchmark requires window and --bench-v1"
    );
    let windowed = mode == "window" || mode == "window-check";
    if windowed {
        #[cfg(not(all(windows, feature = "window")))]
        bail!("window unverified: requires Windows and --features window");
        #[cfg(all(windows, feature = "window"))]
        window::verify_desktop().context("window unverified")?;
    }
    let probe = mode == "probe";
    let capture = match mode.to_str() {
        Some("capture" | "probe") => true,
        Some("no-readback" | "window" | "window-check") => false,
        _ => bail!("unknown mode"),
    };
    let load_begin = bench::anchor(start);
    let load_start = Instant::now();
    let package = Package::open_expected(dir, expected.to_str().context("invalid fingerprint")?)?;
    let load_us = if bench {
        load_start.elapsed()
    } else {
        start.elapsed()
    }
    .as_micros();
    let load_end = bench::anchor(start);
    let output = new_output(Path::new(out))?;
    let gpu = pollster::block_on(Gpu::open(layout))?;
    let mut result = if windowed {
        #[cfg(all(windows, feature = "window"))]
        {
            window::run(
                start,
                &gpu,
                &package,
                mode == "window-check",
                bench,
                &output,
            )
            .context("window unverified")?
        }
        #[cfg(not(all(windows, feature = "window")))]
        unreachable!()
    } else {
        let mut target = Offscreen::new(&gpu, package.manifest().viewport, capture, probe)?;
        replay(
            start,
            &gpu,
            &package,
            Options {
                capture,
                probe,
                bench,
            },
            &output,
            &mut target,
        )?
    };
    gpu.check()?;
    if bench {
        result["benchmark"] = json!("r10-d1b-v1");
        result["pid"] = json!(std::process::id());
        result["startup"] = json!(startup);
        result["load_begin"] = json!(load_begin);
        result["load_end"] = json!(load_end);
        result["cleaned"] = json!(bench::anchor(start));
    }
    result["terrain_layout"] = json!(layout);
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
        .join("../../target")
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

trait Destination {
    fn format(&self) -> wgpu::TextureFormat;
    fn acquire(&mut self, gpu: &Gpu) -> Result<Attachments<'_>>;
    fn diagnostics(
        &mut self,
        _: &Gpu,
        _: &Package,
        _: &Renderer,
        _: &Scene<'_>,
        _: &Path,
    ) -> Result<Option<Value>> {
        Ok(None)
    }
}

struct Attachments<'a> {
    color: wgpu::TextureView,
    depth: &'a wgpu::TextureView,
    offscreen: Option<&'a Offscreen>,
    #[cfg(all(windows, feature = "window"))]
    surface: Option<window::Acquired<'a>>,
}

impl Destination for Offscreen {
    fn format(&self) -> wgpu::TextureFormat {
        gpu::COLOR
    }
    fn acquire(&mut self, _: &Gpu) -> Result<Attachments<'_>> {
        Ok(Attachments {
            color: self.color.clone(),
            depth: &self.depth,
            offscreen: Some(self),
            #[cfg(all(windows, feature = "window"))]
            surface: None,
        })
    }
}

struct Options {
    capture: bool,
    probe: bool,
    bench: bool,
}

fn replay(
    start: Instant,
    gpu: &Gpu,
    package: &Package,
    Options {
        capture,
        probe,
        bench,
    }: Options,
    output: &Path,
    target: &mut impl Destination,
) -> Result<Value> {
    let m = package.manifest();
    let now = move || start.elapsed().as_micros() as u64;
    let renderer = Renderer::new(gpu, target.format(), probe)?;
    let mut checks = probe
        .then(|| probes::Checks::new(package, output))
        .transpose()?;
    let mut scene = Scene::default();
    let mut samples = Samples::default();
    let mut images = Vec::new();
    let mut rows = Vec::new();
    let (done, completed) = mpsc::channel();
    let initialized = bench::anchor(start);
    let mut measurements = Vec::<bench::Row>::new();
    let mut passes = Vec::new();
    let mut diagnostics = None;
    let mut close = Vec::new();
    let mut uploads = 0;
    let mut empty = 0;
    let mut triangles = 0;
    let mut released = 0;
    let mut gallery_instances = 0;

    for pass in 1..=if bench { 4 } else { 1 } {
        let first = measurements.len();
        let begin = bench::anchor(start);
        for f in &m.frames {
            for (i, b) in f.batches.iter().enumerate() {
                // Finish all retries before changing resources or camera.
                let frame = target.acquire(gpu)?;
                let start_us = now();
                let last = i + 1 == f.batches.len();
                let mut meter = bench::UploadMeter {
                    origin: bench.then_some(start),
                    ..Default::default()
                };
                let pending = b
                    .upload
                    .iter()
                    .map(|&id| {
                        Mesh::upload(gpu, &renderer, package, id, &mut meter)
                            .with_context(|| format!("upload {}.{i} id {id}", f.tick))
                    })
                    .collect::<Result<Vec<_>>>()?;
                let upload = pending.iter().map(|m| m.id).collect::<Vec<_>>();
                let upload_triangles: usize = pending.iter().map(Mesh::triangles).sum();
                ensure!(
                    b.accepts(&upload)
                        && upload == b.upload
                        && upload_triangles == b.upload_triangles
                );
                uploads += upload.len();
                let batch_empty = pending.iter().filter(|m| m.instances == 0).count();
                empty += batch_empty;
                triangles += upload_triangles;
                let ready_us = now();
                scene.publish(gpu, &renderer, package, f, b, pending)?;
                let switched_us = now();
                let release = scene.retire(&b.release)?;
                ensure!(release == b.release);
                released += release.len();
                let published_us = now();
                let (audit, selected) = if bench {
                    scene.observe(b)
                } else {
                    scene.audit(f, b, last)
                }
                .with_context(|| format!("audit {}.{i}", f.tick))?;
                gallery_instances += audit.gallery_instances;
                let sample =
                    capture && samples.observe(&f.name, f.center, last, audit.coverage.roots);
                let checked_us = now();

                let mut encoder = gpu.device.create_command_encoder(&Default::default());
                let pre_draw_us = now();
                let draws = renderer.draw(
                    &mut encoder,
                    &frame.color,
                    frame.depth,
                    frame.offscreen.and_then(|t| t.tag.as_ref()),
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
                    .then(|| {
                        frame
                            .offscreen
                            .context("unexpected readback")?
                            .copy(gpu, &mut encoder)
                    })
                    .transpose()?;
                let commands = encoder.finish();
                gpu.check()?;
                let submit_us = now();
                let _submission = gpu
                    .queue
                    .submit([commands])
                    .context("Vulkan submission failed")?;
                let post_draw_us = now();
                let index = rows.len() + measurements.len();
                let tx = done.clone();
                gpu.queue.on_submitted_work_done(move || {
                    let _ = tx.send((index, now()));
                });
                #[cfg(all(windows, feature = "window"))]
                let presentation = frame
                    .surface
                    .map(|s| s.present(gpu, _submission))
                    .transpose()?;
                gpu.check()?;
                let png = if let Some(buffer) = buffer {
                    let target = frame.offscreen.context("offscreen capture")?;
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

                if bench {
                    measurements.push(bench::Row {
                        terrain_layout: gpu.layout,
                        upload_bytes: meter.bytes,
                        pass,
                        tick: f.tick,
                        batch: i,
                        session: f.session,
                        eye: f.eye,
                        yaw: f.yaw,
                        pitch: f.pitch,
                        upload,
                        empty: batch_empty,
                        release,
                        visible: audit.visible,
                        visible_objects: audit.visible_objects,
                        gallery_instances: audit.gallery_instances,
                        upload_triangles,
                        visible_triangles: audit.visible_triangles,
                        submitted: draws.ids,
                        draw_frame: index + 1,
                        draw_calls: draws.calls,
                        primitives: draws.primitives,
                        start_us,
                        ready_us,
                        upload_api_us: meter.us,
                        upload_api_calls: meter.calls,
                        switched_us,
                        published_us,
                        checked_us,
                        pre_draw_us,
                        encoded_us,
                        submit_us,
                        post_draw_us,
                        end_us,
                        gpu_done_us: None,
                        #[cfg(all(windows, feature = "window"))]
                        presentation: presentation.context("benchmark requires surface")?,
                    });
                    continue;
                }
                let mut row = serde_json::to_value(audit)?;
                let header = json!({
                    "terrain_layout":gpu.layout, "upload_api_calls":meter.calls, "upload_bytes":meter.bytes,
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
                #[cfg(all(windows, feature = "window"))]
                if let Some(presentation) = presentation {
                    row["presentation"] = serde_json::to_value(presentation)?;
                }
                rows.push(row);
            }
        }
        let end = bench::anchor(start);
        diagnostics = target.diagnostics(gpu, package, &renderer, &scene, output)?;
        close = scene.close(&m.close)?;
        ensure!(uploads == released + close.len() && uploads == m.resources.len());
        if bench {
            let closed = bench::anchor(start);
            let mut record = bench::Pass {
                pass,
                begin,
                end,
                closed,
                reset: closed,
                batches: measurements.len() - first,
                steps: m.frames.len(),
                uploads,
                empty,
                upload_triangles: triangles,
                gallery_instances,
                released,
                close: std::mem::take(&mut close),
                remaining_ids: 0,
                remaining_objects: 0,
            };
            (uploads, empty, triangles, gallery_instances, released) = (0, 0, 0, 0, 0);
            record.reset = bench::anchor(start);
            passes.push(record);
        }
    }
    let drain_begin = bench::anchor(start);
    let drain_start_us = now();
    gpu.drain()?;
    let drained_us = now();
    let finished = bench::anchor(start);
    let mut callbacks = 0;
    for (index, stamp) in completed.try_iter() {
        if bench {
            let row = &mut measurements[index];
            ensure!(
                stamp >= row.post_draw_us
                    && stamp <= drained_us
                    && row.gpu_done_us.replace(stamp).is_none()
            );
            callbacks += 1;
            continue;
        }
        let row = &mut rows[index];
        ensure!(
            row.get("gpu_done_us").is_none()
                && stamp >= row["post_draw_us"].as_u64().context("submission time")?
        );
        row["gpu_done_us"] = json!(stamp);
        callbacks += 1;
    }
    ensure!(
        callbacks == rows.len() + measurements.len(),
        "missing GPU completions"
    );

    let write_begin = bench::anchor(start);
    let mut log = BufWriter::new(File::create_new(output.join("batches.jsonl"))?);
    for row in &measurements {
        serde_json::to_writer(&mut log, row)?;
        writeln!(log)?;
    }
    for row in &rows {
        serde_json::to_writer(&mut log, row)?;
        writeln!(log)?;
    }
    log.flush()?;
    let write_end = bench::anchor(start);
    for (name, pixels) in &images {
        offscreen::save(&output.join(name), m.viewport, pixels)?;
    }
    let mut graphics = gpu.info.clone();
    graphics["viewport"] = json!(m.viewport);
    graphics["fov"] = json!(m.frames[0].fov_y_deg);
    graphics["near"] = json!(m.clip[0]);
    graphics["far"] = json!(m.clip[1]);
    if bench {
        return Ok(json!({
            "fingerprint":package.fingerprint(),"geometry_sha256":m.geometry_sha256,"graphics":graphics,
            "passes":passes,"batches":measurements.len(),"gpu_completed":callbacks,"captures":images.len(),
            "initialized":initialized,"drain_begin":drain_begin,"drain_start_us":drain_start_us,
            "drained_us":drained_us,"finished":finished,"write_begin":write_begin,"write_end":write_end,
        }));
    }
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
    if let Some(report) = diagnostics {
        summary["diagnostics"] = report;
    }
    Ok(summary)
}
