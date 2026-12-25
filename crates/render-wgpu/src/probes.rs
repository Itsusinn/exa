use crate::reference::{Pixel, View};
use anyhow::{ensure, Context, Result};
use exa_render_scene::{Batch, Frame, Key, Level, Manifest, Package};
use glam::DVec3;
use serde::Serialize;
use serde_json::{json, Value};
use std::{
    collections::{BTreeMap, BTreeSet},
    fs::{self, File},
    io::Write,
    path::Path,
};

struct Readback<'a> {
    colors: &'a [[u8; 4]],
    z: &'a [[u8; 4]],
    tags: &'a [[u8; 4]],
}
impl<'a> Readback<'a> {
    fn new(data: &'a [u8], view: &View) -> Result<Self> {
        let n = view.width * view.height;
        ensure!(data.len() == n * 12);
        let (colors, rest) = data.as_chunks::<4>().0.split_at(n);
        let (z, tags) = rest.split_at(n);
        Ok(Self { colors, z, tags })
    }
    fn tag(&self, i: usize) -> u32 {
        u32::from_le_bytes(self.tags[i])
    }
    fn depth(&self, i: usize) -> f32 {
        f32::from_le_bytes(self.z[i])
    }
}

fn allowed(m: &Manifest, session: u32, b: &Batch) -> Result<Vec<bool>> {
    let mut tags = vec![false; 1 + 4 * m.resources.len()];
    tags[0] = true;
    for &id in &b.visible {
        let r = &m.resources[id];
        ensure!(session == r.session);
        if !r.surfaces.is_empty() {
            let rows = if matches!(r.key, Key::Gallery { .. }) {
                4
            } else {
                1
            };
            tags[id * 4 + 1..=id * 4 + rows].fill(true);
        }
    }
    Ok(tags)
}
fn valid(tags: &[bool], tag: u32, z: f32, color: [u8; 4]) -> bool {
    tags.get(tag as usize) == Some(&true)
        && (0.0..=1.0).contains(&z)
        && color[3] == 255
        && if tag == 0 {
            z == 0. && color == [151, 185, 208, 255]
        } else {
            z > 0.
        }
}
pub(super) fn resource(tag: u32) -> usize {
    ((tag - 1) / 4) as usize
}
pub(super) fn matches_reference(p: Pixel, tag: u32, t: f64) -> bool {
    tag == p.front.tag && (tag == 0 || (p.front.t() - t).abs() <= p.front.tolerance())
}

#[derive(Default, Serialize)]
struct Cross {
    interior_hits: usize,
    interior_clear: usize,
    uncertain: usize,
    uncertain_id_diff: usize,
    mismatches: usize,
    max_error_m: f64,
    occluded: usize,
    far_shell: usize,
    max_horizontal_m: f64,
    examples: BTreeMap<&'static str, Value>,
    gallery: BTreeSet<u32>,
    negative_lod_pairs: usize,
    near_far_pairs: usize,
    ground_clear: usize,
    cpu_ground_clear: usize,
    enclosed_clear: usize,
    cpu_enclosed_clear: usize,
    gallery_fragments: BTreeMap<usize, usize>,
    gallery_cpu_visible: BTreeMap<u32, usize>,
}
fn tile(key: &Key) -> Option<([i32; 2], i32)> {
    match *key {
        Key::Near {
            origin: [x, _, z], ..
        } => Some(([x, z], 0)),
        Key::Far { origin, stride, .. } => Some((origin, i32::from(stride))),
        _ => None,
    }
}
// Match actual neighboring footprints, not merely two distant objects
// projected onto adjacent pixels.
fn seam(a: &Key, b: &Key) -> Option<&'static str> {
    let (p, s) = tile(a)?;
    let (q, t) = tile(b)?;
    if s == t {
        return None;
    }
    for i in 0..2 {
        let j = 1 - i;
        if p[i] + s.max(1) * 16 == q[i]
            && p[j] < q[j] + t.max(1) * 16
            && q[j] < p[j] + s.max(1) * 16
        {
            if s == 0 || t == 0 {
                return Some("near_far");
            }
            if q[i] < 0 || p[j].max(q[j]) < 0 {
                return Some("negative_lod");
            }
        }
    }
    None
}

// Sky touches the frame. Disconnected clear islands may also be real
// openings between leaves. Keep this separate from the ground-ray gate.
fn enclosed(w: usize, mut clear: Vec<bool>) -> (usize, Option<usize>) {
    let n = clear.len();
    let mut stack = Vec::new();
    for i in 0..n {
        if i < w || i >= n - w || i % w == 0 || i % w == w - 1 {
            stack.push(i);
        }
    }
    while let Some(i) = stack.pop() {
        if !std::mem::take(&mut clear[i]) {
            continue;
        }
        if i >= w {
            stack.push(i - w);
        }
        if i + w < n {
            stack.push(i + w);
        }
        if i % w > 0 {
            stack.push(i - 1);
        }
        if i % w < w - 1 {
            stack.push(i + 1);
        }
    }
    (
        clear.iter().filter(|b| **b).count(),
        clear.iter().position(|b| *b),
    )
}

fn compare(m: &Manifest, v: &View, r: &Readback, cpu: &[Pixel]) -> Cross {
    let (enclosed_clear, island) = enclosed(v.width, r.tags.iter().map(|t| *t == [0; 4]).collect());
    let mut c = Cross {
        enclosed_clear,
        cpu_enclosed_clear: enclosed(v.width, cpu.iter().map(|p| p.front.tag == 0).collect()).0,
        ..Cross::default()
    };
    if let Some(i) = island {
        c.examples.insert(
            "island",
            json!([
                [i % v.width, i / v.width],
                cpu[i].front.tag,
                cpu[i].interior(),
                v.ground(i).is_some(),
                [
                    r.tag(i - 1),
                    r.tag(i + 1),
                    r.tag(i - v.width),
                    r.tag(i + v.width)
                ]
            ]),
        );
    }
    for (i, &p) in cpu.iter().enumerate() {
        let tag = r.tag(i);
        let t = v.distance(r.depth(i));
        let xy = [i % v.width, i / v.width];
        if tag == 0 {
            if let Some(g) = v.ground(i) {
                c.ground_clear += 1;
                c.examples
                    .entry("ground_clear")
                    .or_insert_with(|| json!([xy, g.to_array(), p.front.tag]));
            }
        }
        if p.front.tag == 0 && v.ground(i).is_some() {
            c.cpu_ground_clear += 1;
        }
        if p.front.tag != 0 && matches!(m.resources[resource(p.front.tag)].key, Key::Gallery { .. })
        {
            *c.gallery_cpu_visible.entry(p.front.tag).or_default() += 1;
        }
        if !p.interior() {
            c.uncertain += 1;
            c.uncertain_id_diff += usize::from(tag != p.front.tag);
            continue;
        }
        if !matches_reference(p, tag, t) {
            c.mismatches += 1;
            c.examples.entry("error").or_insert_with(|| {
                json!([xy, tag, t, p.front.tag, p.front.t(), p.front.tolerance()])
            });
            continue;
        }
        if tag == 0 {
            c.interior_clear += 1;
            continue;
        }
        c.interior_hits += 1;
        c.max_error_m = c.max_error_m.max((t - p.front.t()).abs());
        let key = &m.resources[resource(tag)].key;
        if matches!(key, Key::Gallery { .. }) {
            c.gallery.insert(tag);
        }
        if p.back.tag != 0 && p.back.t() - t > 0.1 {
            c.occluded += 1;
            c.examples
                .entry("occlusion")
                .or_insert_with(|| json!([xy, tag, t, p.front.t(), p.back.tag, p.back.t()]));
        }
        let delta = v.ray(i) * t;
        let d = delta.x.hypot(delta.z);
        c.max_horizontal_m = c.max_horizontal_m.max(d);
        if d > 1536. && delta.length() <= 2048. && matches!(key, Key::Far { .. }) {
            c.far_shell += 1;
            c.examples
                .entry("far")
                .or_insert_with(|| json!([xy, tag, t, p.front.t(), d, delta.length()]));
        }
        for j in [i + 1, i + v.width] {
            if j >= cpu.len() || (j == i + 1 && j % v.width == 0) {
                continue;
            }
            let other = r.tag(j);
            if other == 0 || other == tag || !cpu[j].interior() || cpu[j].front.tag != other {
                continue;
            }
            // Require a spatially close pair across the shared tile boundary,
            // excluding silhouettes that hide the actual join.
            if delta.distance(v.ray(j) * v.distance(r.depth(j))) > 1. {
                continue;
            }
            let k = &m.resources[resource(other)].key;
            if let Some(kind) = seam(key, k).or_else(|| seam(k, key)) {
                if kind == "near_far" {
                    c.near_far_pairs += 1;
                } else {
                    c.negative_lod_pairs += 1;
                }
                c.examples.entry(kind).or_insert_with(|| {
                    json!([
                        xy,
                        tag,
                        t,
                        [j % v.width, j / v.width],
                        other,
                        v.distance(r.depth(j))
                    ])
                });
            }
        }
    }
    c
}

pub struct Checks<'a> {
    package: &'a Package,
    output: &'a Path,
    log: File,
    fixed: usize,
    cross: usize,
    occluded: usize,
    lod: usize,
    near_far: usize,
    errors: usize,
    gallery: usize,
    old_sections: BTreeSet<usize>,
    latest: BTreeMap<[i32; 3], usize>,
    forest: crate::handoff::Forest,
}
impl<'a> Checks<'a> {
    pub fn new(package: &'a Package, output: &'a Path) -> Result<Self> {
        Ok(Self {
            package,
            output,
            log: File::create_new(output.join("probes.jsonl"))?,
            fixed: 0,
            cross: 0,
            occluded: 0,
            lod: 0,
            near_far: 0,
            errors: 0,
            gallery: 0,
            old_sections: BTreeSet::new(),
            latest: BTreeMap::new(),
            forest: Default::default(),
        })
    }
    pub fn inspect(
        &mut self,
        f: &Frame,
        i: usize,
        pose: &Frame,
        data: &[u8],
        sample: bool,
        cells: Option<Vec<Value>>,
    ) -> Result<()> {
        let m = self.package.manifest();
        let b = &f.batches[i];
        // A pending edit may hold the old mesh until replacement. Once the
        // replacement is selected, never return to an older upload at this origin.
        if matches!(f.name.as_str(), "targets" | "mine" | "reconnected") {
            for &id in &b.visible {
                if let Key::Near { origin, .. } = m.resources[id].key {
                    ensure!(
                        self.latest.insert(origin, id).is_none_or(|last| id >= last),
                        "edit rollback {id}"
                    );
                }
            }
        }
        let view = View::new(m, pose);
        let r = Readback::new(data, &view)?;
        let allowed = allowed(m, f.session, b)?;
        let mut counts = vec![0usize; allowed.len()];
        for k in 0..r.tags.len() {
            let tag = r.tag(k);
            ensure!(
                valid(&allowed, tag, r.depth(k), r.colors[k]),
                "pixel {k}: invalid tag {tag}, depth {}, color {:?}",
                r.depth(k),
                r.colors[k]
            );
            counts[tag as usize] += 1;
        }
        let histogram = counts
            .iter()
            .enumerate()
            .filter(|(_, n)| **n != 0)
            .collect::<BTreeMap<_, _>>();
        let fixed = cells.is_some();
        let mut row = json!({"fingerprint":self.package.fingerprint(),"session":f.session,"tick":f.tick,"batch":i,"pose":pose.name,"eye":pose.eye,"yaw":pose.yaw,"pitch":pose.pitch,"mapped":true,"histogram":histogram});
        row["fixed"] = json!(fixed);
        row["level"] = json!(b.coverage.level);
        if let Some(cells) = cells {
            row["cells"] = json!(cells);
        }
        if f.name.starts_with("forest") {
            row["transition"] = serde_json::to_value(self.forest.observe(m, f, b, &view, r.tags)?)?;
        }
        if sample || f.name.starts_with("forest") || (i == 0 && f.name == "reconnected") || fixed {
            let mut fragments = vec![0; allowed.len()];
            let cpu = view.raster(self.package, b, &mut fragments)?;
            let mut c = compare(m, &view, &r, &cpu);
            for &id in &b.visible {
                if let Key::Gallery { translations, .. } = &m.resources[id].key {
                    for row in 0..translations.len() {
                        let tag = id * 4 + row + 1;
                        c.gallery_fragments.insert(tag, fragments[tag]);
                        ensure!(
                            (counts[tag] > 0) == c.gallery_cpu_visible.contains_key(&(tag as u32)),
                            "gallery {tag}"
                        );
                    }
                }
            }
            if c.mismatches > 0 {
                eprintln!("{}.{} {} {:?}", f.tick, i, c.mismatches, c.examples);
            }
            self.errors += c.mismatches;
            self.occluded += c.occluded;
            self.lod += c.negative_lod_pairs;
            self.near_far += c.near_far_pairs;
            self.cross += 1;
            self.gallery += c.gallery.len();
            if sample {
                ensure!(c.interior_hits > 0);
            }
            if f.name == "aerial" && sample {
                ensure!(c.far_shell > 0);
            }
            if b.coverage.level == Some(Level::Full) {
                self.errors += c.ground_clear + c.cpu_ground_clear;
                if matches!(f.name.as_str(), "forest" | "aerial") {
                    ensure!(b.fallback.is_empty() && c.negative_lod_pairs > 0 && c.occluded > 0);
                    let mut degraded = 0;
                    for &id in &b.visible {
                        if let Key::Far {
                            stride,
                            effective_stride,
                            ..
                        } = m.resources[id].key
                        {
                            degraded += usize::from(effective_stride > stride.into());
                        }
                    }
                    row["degraded_tiles"] = json!(degraded);
                    // Audit already establishes every column in the 9x9 roots.
                    for (column, eye) in f.center.into_iter().zip([f.eye[0], f.eye[2]]) {
                        let origin = (column.div_euclid(32) * 512) as f32;
                        ensure!(
                            (origin..=origin + 512.).contains(&eye),
                            "2048m square exceeds roots"
                        );
                    }
                }
            }
            row["cpu"] = serde_json::to_value(c)?;
        }
        if sample || fixed {
            let name = format!(
                "{:03}-{i:02}-{}.bin",
                f.tick,
                if fixed { "fixed" } else { &f.name }
            );
            fs::write(self.output.join(&name), data)?;
            row["raw"] = json!(name);
        }
        writeln!(self.log, "{row}")?;
        Ok(())
    }
    pub fn fixed(&mut self, f: &Frame, i: usize, pose: &Frame, data: &[u8]) -> Result<()> {
        let m = self.package.manifest();
        let view = View::new(m, pose);
        let r = Readback::new(data, &view)?;
        let b = &f.batches[i];
        let mut cells = Vec::new();
        for step in m.frames.iter().filter(|s| s.edit.is_some()) {
            let edit = step.edit.as_ref().unwrap();
            let cell = DVec3::from(edit.voxel.map(f64::from));
            let origin = edit.voxel.map(|x| x.div_euclid(16) * 16);
            let id = *b
                .visible
                .iter()
                .find(|&&id| matches!(m.resources[id].key,Key::Near{origin:o,..} if o==origin))
                .context("missing edit section")?;
            ensure!(self.old_sections.insert(id), "old edit ID");
            let mut points = Vec::new();
            for y in [0.55, -0.45] {
                let k = view.pixel(cell + DVec3::new(0.4, y, 1.));
                let tag = r.tag(k);
                let hit = view.eye + view.ray(k) * view.distance(r.depth(k));
                let present = y < 0. || f.tick < step.tick;
                if present {
                    ensure!(
                        tag != 0 && resource(tag) == id && (hit.z - cell.z - 1.).abs() < 0.001,
                        "edit front"
                    );
                } else {
                    ensure!(tag == 0 || hit.z < cell.z, "edit remained {hit:?}");
                }
                points.push(json!([
                    k % view.width,
                    k / view.width,
                    tag,
                    hit.to_array(),
                    present
                ]));
            }
            cells.push(json!({"voxel":edit.voxel,"id":id,"points":points}));
        }
        self.fixed += 1;
        self.inspect(f, i, pose, data, false, Some(cells))
    }
    pub fn finish(self) -> Result<Value> {
        let summary = json!({"attachment":"R32Uint","fixed_completed_by_map":self.fixed,"refinements":self.forest.refinements,"direct_pixels":self.forest.direct,"cross":self.cross,"errors":self.errors,"lod":self.lod,"near_far":self.near_far,"occluded":self.occluded,"gallery":self.gallery});
        ensure!(
            self.fixed == 4
                && self.errors == 0
                && self.lod > 0
                && self.near_far > 0
                && self.occluded > 0
                && self.gallery > 0
                && self.forest.direct > 0,
            "{summary}"
        );
        Ok(summary)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn only_current_tags_and_consistent_depth() {
        // 0 clear, 1 retired, 5 terrain, 6 invalid terrain row, 9..12 gallery.
        let mut mask = [false; 13];
        mask[0] = true;
        mask[5] = true;
        mask[9..].fill(true);
        let sky = [151, 185, 208, 255];
        assert!(valid(&mask, 0, 0., sky));
        assert!(!valid(&mask, 0, 0., [0, 0, 0, 255]));
        assert!(!valid(&mask, 0, 0.5, sky));
        for tag in [1, 6, 8, 13, u32::MAX] {
            assert!(!valid(&mask, tag, 0.5, sky));
        }
        for tag in [5, 9, 12] {
            assert!(valid(&mask, tag, 0.5, sky));
            for z in [0., -0.1, 1.01, f32::NAN, f32::INFINITY] {
                assert!(!valid(&mask, tag, z, sky));
            }
        }
    }

    #[test]
    fn adjacent_negative_footprints_exclude_corner_and_gap() {
        let far = |x, z, stride| Key::Far {
            origin: [x, z],
            stride,
            effective_stride: stride.into(),
            revision: "1".into(),
            mesh_revision: "1".into(),
        };
        let a = far(-64, -32, 2);
        assert_eq!(seam(&a, &far(-32, -16, 1)), Some("negative_lod"));
        assert_eq!(seam(&a, &far(-32, 0, 1)), None);
        assert_eq!(seam(&a, &far(-16, -16, 1)), None);
        assert_eq!(seam(&a, &far(-32, -32, 2)), None);
        let near = Key::Near {
            origin: [-32, 16, -16],
            serial: "1".into(),
        };
        assert_eq!(seam(&a, &near), Some("near_far"));
    }
    #[test]
    fn sky_reaches_border_but_a_hole_does_not() {
        let mut mask = vec![false; 25];
        mask[0] = true;
        mask[12] = true;
        assert_eq!(enclosed(5, mask.clone()).0, 1);
        mask[7] = true;
        mask[2] = true;
        assert_eq!(enclosed(5, mask).0, 0);
    }
}
