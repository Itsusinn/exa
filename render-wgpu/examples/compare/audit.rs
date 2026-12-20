use super::records::{fields, number, pose, Log, Timeline};
use anyhow::{ensure, Context, Result};
use exa_render_scene::{Frame, Key, Level, Manifest, Package};
use exa_render_wgpu::{Cut, Samples};
use serde_json::{json, Value};
use std::{collections::BTreeSet, path::Path};

pub struct Sample {
    pub name: String,
    pub full: bool,
    pub key: Value,
}

#[derive(Default)]
pub struct Audit {
    live: BTreeSet<usize>,
    uploads: usize,
    triangles: usize,
    released: usize,
    gallery: usize,
    empty: usize,
    sampler: Samples,
    pub samples: Vec<Sample>,
    pub draws: Vec<Value>,
    quality: bool,
    godot: Timeline,
    wgpu: Timeline,
    probe: Option<Log>,
    fixed: usize,
    crosses: usize,
    pub extra_files: BTreeSet<String>,
}

fn copies(m: &Manifest, id: usize) -> usize {
    let r = &m.resources[id];
    match &r.key {
        Key::Gallery { translations, .. } => translations.len(),
        _ => usize::from(!r.surfaces.is_empty()),
    }
}

impl Audit {
    pub fn new(probe: Option<&Path>, quality: bool) -> Result<Self> {
        let mut audit = Self {
            quality,
            ..Self::default()
        };
        if let Some(dir) = probe {
            audit.probe = Some(Log::open(dir, "probes.jsonl")?);
            audit.extra_files.insert("probes.jsonl".into());
        }
        Ok(audit)
    }

    fn probe_row(
        &mut self,
        p: &Package,
        f: &Frame,
        i: usize,
        sample: bool,
        fixed: bool,
    ) -> Result<()> {
        let Some(log) = &mut self.probe else {
            return Ok(());
        };
        let row = log.next()?;
        let m = p.manifest();
        let view = if fixed {
            self.fixed += 1;
            m.frames
                .iter()
                .find(|v| v.name == "targets")
                .context("fixed pose")?
        } else {
            f
        };
        let b = &f.batches[i];
        pose(&row, view)?;
        fields(
            &row,
            &json!({"fingerprint":p.fingerprint(),"session":f.session,"tick":f.tick,
            "batch":i,"fixed":fixed,"mapped":true,"pose":view.name,"level":b.coverage.level}),
        )?;
        let histogram = row["histogram"]
            .as_object()
            .context("missing tag histogram")?;
        let mut total = 0u64;
        let selected = b.visible.iter().copied().collect::<BTreeSet<_>>();
        for (key, count) in histogram {
            let tag = key.parse::<usize>()?;
            let n = count.as_u64().context("invalid pixel count")?;
            ensure!(tag.to_string() == *key && n > 0, "invalid histogram entry");
            total = total.checked_add(n).context("histogram overflow")?;
            if tag != 0 {
                let id = (tag - 1) / 4;
                ensure!(
                    selected.contains(&id) && (tag - 1) % 4 < copies(m, id),
                    "stale probe tag {tag}"
                );
            }
        }
        ensure!(
            total == u64::from(m.viewport[0]) * u64::from(m.viewport[1]),
            "incomplete histogram"
        );
        if sample || fixed || f.name.starts_with("forest") || (i == 0 && f.name == "reconnected") {
            self.crosses += 1;
            fields(&row["cpu"], &json!({"mismatches":0}))?;
            if b.coverage.level == Some(Level::Full) {
                fields(&row["cpu"], &json!({"ground_clear":0,"cpu_ground_clear":0}))?;
            }
            if sample {
                ensure!(number(&row["cpu"], "interior_hits")? > 0);
            }
        }
        if sample || fixed {
            let name = format!(
                "{:03}-{i:02}-{}.bin",
                f.tick,
                if fixed { "fixed" } else { &f.name }
            );
            ensure!(
                row["raw"] == name && self.extra_files.insert(name),
                "probe raw file mismatch"
            );
        } else {
            ensure!(row.get("raw").is_none());
        }
        Ok(())
    }

    pub fn batch(
        &mut self,
        p: &Package,
        f: &Frame,
        i: usize,
        g: Option<&Value>,
        w: Option<&Value>,
        capture: bool,
    ) -> Result<()> {
        let m = p.manifest();
        let b = &f.batches[i];
        let last = i + 1 == f.batches.len();
        for &id in &b.upload {
            ensure!(
                id == self.uploads && self.live.insert(id),
                "duplicate upload {id}"
            );
            self.uploads += 1;
            self.empty += usize::from(copies(m, id) == 0);
        }
        for id in &b.release {
            ensure!(self.live.remove(id), "invalid release {id}");
            self.released += 1;
        }
        let (mut meshes, mut objects, mut far, mut far_indices) = (0, 0, 0, 0);
        let layout = w
            .map(super::records::layout)
            .transpose()?
            .flatten()
            .unwrap_or_default();
        let (mut buffers, mut bytes) = (0, 0);
        for &id in &self.live {
            let r = &m.resources[id];
            ensure!(r.session == f.session, "stale resident {id}");
            let n = copies(m, id);
            meshes += usize::from(n > 0);
            objects += n;
            if matches!(r.key, Key::Far { .. }) {
                far += 1;
                far_indices += m.triangles(id).context("far geometry")? * 3;
            }
            let (count, size) = super::records::geometry(m, id, layout)?;
            buffers += count;
            bytes += size;
        }
        ensure!(far_indices == b.coverage.vertices);
        let mut cut = Cut::default();
        let mut submitted = Vec::new();
        let (mut calls, mut visible_objects, mut gallery, mut gallery_triangles) = (0, 0, 0, 0);
        for &id in &b.visible {
            ensure!(self.live.contains(&id), "nonresident selection {id}");
            let r = &m.resources[id];
            let n = copies(m, id);
            if n > 0 {
                submitted.push(id);
            }
            calls += r.surfaces.len();
            visible_objects += n;
            let tris = m.triangles(id).context("selected geometry")?;
            if matches!(r.key, Key::Gallery { .. }) {
                gallery += n;
                gallery_triangles += n * tris;
            } else if !b.fallback.contains(&id) {
                cut.add(id, &r.key, tris)?;
            }
        }
        self.gallery += gallery;
        let coverage = cut.measure(f.center)?;
        coverage.check(&b.coverage, if last { f.gate } else { None }, far)?;
        let upload = m.count(&b.upload, false)?;
        let visible = m.count(&b.visible, true)?;
        ensure!(upload == b.upload_triangles && visible == b.visible_triangles);
        self.triangles += upload;
        let common = json!({
            "session":f.session,"tick":f.tick,"batch":i,"last":last,"name":f.name,
            "center":f.center,"epoch":f.replay_epoch,"network_epoch":f.network_epoch,
            "sim_tick":f.sim_tick,"logical_ms":f.logical_ms,"cut":f.cut,"gate":f.gate,
            "edit":f.edit,"plan":b.coverage,"upload":b.upload,"visible":b.visible,
            "release":b.release,"fallback":b.fallback,"live":self.live,"meshes":meshes,
            "objects":objects,"visible_objects":visible_objects,"far_resources":far,
            "gallery_instances":gallery,"gallery_triangles":gallery_triangles,
            "upload_triangles":upload,"visible_triangles":visible
        });
        let measured = serde_json::to_value(&coverage)?;
        let sample = capture
            && self
                .sampler
                .observe(&f.name, f.center, last, coverage.roots);
        let png = sample.then(|| format!("{:03}-{i:02}-{}.png", f.tick, f.name));
        for (side, row) in [("Godot", g), ("wgpu", w)] {
            let Some(row) = row else { continue };
            fields(row, &common)
                .and_then(|_| fields(row, &measured))
                .and_then(|_| pose(row, f))
                .context(side)?;
            ensure!(
                row.get("png") == png.as_ref().map(|s| json!(s)).as_ref(),
                "{side} unexpected or missing PNG, expected {png:?}"
            );
        }
        if let Some(w) = w {
            super::records::upload(m, &b.upload, w)?;
            fields(
                w,
                &json!({"submitted":submitted,"buffers":buffers,"buffer_bytes":bytes,
            "draw_calls":calls,"primitives":visible}),
            )
            .context("wgpu draw")?;
            self.wgpu
                .check(w, true, sample || self.probe.is_some())
                .context("wgpu timeline")?;
        }
        let mut draw = json!({});
        if let Some(g) = g {
            super::records::viewport(g, visible as u64, last && f.gate.is_some(), self.quality)?;
            self.godot
                .check(g, false, sample)
                .context("Godot timeline")?;
            draw["godot_viewport"] = json!({"frame":g["draw_frame"],"calls":g["draw_calls"],"primitives":g["primitives"]});
            if self.quality {
                for key in ["shadow_calls", "shadow_primitives"] {
                    draw["godot_viewport"][key] = g[key].clone();
                }
            }
        }
        if let Some(w) = w {
            draw["wgpu_submission"] =
                json!({"frame":w["draw_frame"],"calls":calls,"triangles":visible});
        }
        self.probe_row(p, f, i, sample, false)?;
        if last && matches!(f.name.as_str(), "targets" | "mine" | "reconnected") {
            self.probe_row(p, f, i, false, true)?;
        }
        let key = json!({"session":f.session,"tick":f.tick,"batch":i,"name":f.name,"roots":coverage.roots,
            "columns":coverage.columns,"level":b.coverage.level});
        if let Some(name) = png {
            self.samples.push(Sample {
                name,
                full: b.coverage.level == Some(Level::Full)
                    && matches!(f.name.as_str(), "forest" | "aerial"),
                key: key.clone(),
            });
        }
        draw["key"] = key;
        self.draws.push(draw);
        Ok(())
    }

    pub fn finish(&mut self, p: &Package, g: Option<&Value>, w: Option<&Value>) -> Result<Value> {
        let m = p.manifest();
        for id in &m.close {
            ensure!(self.live.remove(id), "invalid close {id}");
        }
        ensure!(
            self.live.is_empty()
                && self.uploads == m.resources.len()
                && self.uploads == self.released + m.close.len()
        );
        let totals = json!({"steps":m.frames.len(),"batches":self.draws.len(),"uploads":self.uploads,
            "upload_triangles":self.triangles,"empty":self.empty,"released":self.released,
            "gallery_instances":self.gallery,"close":m.close,"remaining_ids":0,"remaining_objects":0});
        if let Some(g) = g {
            fields(g, &totals).context("Godot totals")?;
            // B3 elapsed is relative to script startup, row timestamps to engine startup.
            let replay = self.godot.end - self.godot.start;
            ensure!(
                number(g, "elapsed_ms")?
                    >= number(g, "load_us")?
                        .checked_add(replay)
                        .context("elapsed overflow")?
                        / 1000,
                "Godot elapsed time"
            );
        }
        let Some(w) = w else { return Ok(totals) };
        fields(w, &totals).context("wgpu totals")?;
        fields(
            w,
            &json!({"captures":self.samples.len(),"gpu_completed":self.draws.len()}),
        )?;
        let drained = number(w, "drained_us")?;
        let start = number(w, "drain_start_us")?;
        ensure!(
            self.wgpu.end <= start
                && start <= drained
                && self.wgpu.done <= drained
                && number(w, "elapsed_ms")? == drained / 1000,
            "drain timestamps"
        );
        if let Some(log) = self.probe.take() {
            log.finish()?;
            fields(
                &w["probes"],
                &json!({"attachment":"R32Uint","errors":0,
                "cross":self.crosses,"fixed_completed_by_map":self.fixed}),
            )?;
            for field in [
                "refinements",
                "direct_pixels",
                "lod",
                "near_far",
                "occluded",
                "gallery",
            ] {
                ensure!(
                    number(&w["probes"], field)? > 0,
                    "missing probe evidence {field}"
                );
            }
        } else {
            ensure!(w.get("probes").is_none());
        }
        Ok(totals)
    }
}
