//! Only this binary feature links the production client, capture and replay crates.
mod geometry;
use anyhow::{bail, ensure, Context, Result};
use exa_client::{distant::Mesher, mesh::Mesh, presentation};
use exa_render_capture::{Dataset, Scene};
use exa_render_replay::{
    coverage::{Changes, Display, Network, Snapshot, StageError, Ticket, Version, Work},
    Change, Step,
};
use exa_render_scene::*;
use geometry::Geometry;
use std::{
    cmp::Reverse,
    collections::BTreeMap,
    fs,
    io::Read,
    path::Path,
    time::{Duration, Instant},
};

const TIMEOUT: Duration = Duration::from_secs(120);

fn level(c: exa_render_replay::Coverage) -> Level {
    use exa_render_replay::Coverage::*;
    match c {
        Near => Level::Near,
        Guard => Level::Guard,
        Full => Level::Full,
    }
}
fn report(d: &Display) -> Coverage {
    // No external jobs remain at a planning boundary. Display tracks all staged results.
    let r = d.report(Work::default());
    Coverage {
        level: r.level.map(level),
        near_total: r.near_total,
        near_current: r.near_current,
        guard_total: r.guard_total,
        guard_current: r.guard_current,
        roots_total: r.roots_total,
        roots_covered: r.roots_covered,
        columns_total: r.columns_total,
        covered_columns: r.covered_columns,
        wanted: r.wanted,
        received: r.received,
        uploaded: r.uploaded,
        outdated: r.outdated,
        staged: r.staged,
        nodes: r.nodes,
        vertices: r.vertices,
        fallback_sections: r.fallback_sections,
        fallback_vertices: r.fallback_vertices,
        expired: r.expired,
    }
}
#[derive(Default)]
struct Planner {
    display: Display,
    far: Mesher,
    pending: BTreeMap<Ticket, (Mesh, u16)>,
    resident: BTreeMap<Ticket, usize>,
    geometry: Geometry,
    gallery: Vec<usize>,
    session: u64,
}
impl Planner {
    fn sync(&mut self, scene: &mut Scene<'_>, f: &Frame) -> Result<Vec<usize>> {
        let session = u64::from(f.session);
        if session != self.session {
            self.far.reset();
            self.session = session;
        }
        ensure!(self.pending.is_empty() && self.display.ready().is_empty());
        let dirty = scene.take_dirty_chunks();
        let m = scene.model();
        let d = &m.distant;
        ensure!(
            d.center == f.center && d.epoch == u64::from(f.network_epoch),
            "authority mismatch"
        );
        let changes = self
            .display
            .sync(
                Snapshot {
                    network: Network {
                        session,
                        epoch: d.epoch,
                    },
                    center: d.center,
                    world_ready: m.ready,
                    raw: d
                        .tiles
                        .iter()
                        .map(|(&k, t)| {
                            (
                                k,
                                Version {
                                    revision: t.revision,
                                    mesh_revision: t.mesh_revision,
                                },
                            )
                        })
                        .collect(),
                    sections: m.terrain.blocks.keys().copied().collect(),
                    dirty,
                },
                f.logical_ms.into(),
            )
            .map_err(anyhow::Error::msg)?;
        ensure!(
            self.display.wanted() == &d.desired
                && self.display.leaves() == &d.leaves
                && self.display.roots() == &d.roots.iter().copied().collect(),
            "plan mismatch"
        );
        self.far
            .set_fallback_columns(self.display.fallback_priority().into_iter());
        let mut released = self.release(changes)?;
        released.append(&mut self.gallery);
        Ok(released)
    }
    fn release(&mut self, changes: Changes) -> Result<Vec<usize>> {
        ensure!(
            changes.cancelled.is_empty() && changes.retagged.is_empty(),
            "undrained CPU work"
        );
        changes
            .released
            .iter()
            .map(|t| self.resident.remove(t).context("unknown release"))
            .collect()
    }
    fn stage(&mut self, t: Ticket, mesh: Mesh, effective: u16) -> Result<()> {
        match self.display.stage(t, mesh.vertices.len()) {
            Ok(()) => ensure!(self.pending.insert(t, (mesh, effective)).is_none()),
            Err(StageError::Duplicate | StageError::Stale) => return Ok(()),
            Err(StageError::OverBudget) => bail!("over budget {t:?}"),
        }
        Ok(())
    }
    fn collect(&mut self, scene: &mut Scene<'_>) -> Result<(u128, u128)> {
        let start = Instant::now();
        for (origin, t) in self.display.pending_near().collect::<Vec<_>>() {
            self.stage(t, presentation::terrain_chunk(scene.model(), origin), 1)?;
            ensure!(start.elapsed() < TIMEOUT, "near timeout");
        }
        let near = start.elapsed().as_micros();
        let start = Instant::now();
        while !scene.model().distant.dirty.is_empty() || self.far.in_flight() || self.far.ready() {
            if let Some(r) = scene.take_distant(&mut self.far) {
                let k = r.key;
                self.stage(
                    Ticket::Far {
                        network: Network {
                            session: k.generation,
                            epoch: k.epoch,
                        },
                        tile: k.tile,
                        version: Version {
                            revision: k.revision,
                            mesh_revision: k.mesh_revision,
                        },
                    },
                    r.mesh,
                    r.effective_stride,
                )?;
            } else {
                std::thread::sleep(Duration::from_micros(200));
            }
            if let Some(e) = self.far.error() {
                bail!("{e}")
            }
            ensure!(start.elapsed() < TIMEOUT, "distant timeout");
        }
        ensure!(self.far.error().is_none() && self.display.pending_near().next().is_none());
        Ok((near, start.elapsed().as_micros()))
    }
    fn complete(
        &mut self,
        f: &Frame,
        resources: &mut Vec<Resource>,
        release: &mut Vec<usize>,
    ) -> Result<Vec<usize>> {
        // Sort only tickets admitted together by B1. No victim or slot may be promised twice.
        let mut allowed = self.display.uploads(usize::MAX);
        allowed.tickets.sort_by_key(|t| match t {
            Ticket::Near { .. } => Reverse(64),
            Ticket::Far { tile, .. } => Reverse(tile.stride),
        });
        allowed.tickets.truncate(LIMIT);
        ensure!(
            !allowed.tickets.is_empty() || self.pending.is_empty(),
            "stalled, priority {:?}",
            allowed.prioritize
        );
        let changes = self
            .display
            .complete(allowed.tickets.iter().copied(), f.logical_ms.into());
        ensure!(changes.installed == allowed.tickets, "partial handoff");
        release.extend(self.release(changes)?);
        let mut upload = Vec::new();
        for t in allowed.tickets {
            let (mesh, effective_stride) =
                self.pending.remove(&t).context("missing CPU geometry")?;
            let (network, key) = match t {
                Ticket::Near {
                    network,
                    origin,
                    serial,
                } => (
                    network,
                    Key::Near {
                        origin,
                        serial: serial.to_string(),
                    },
                ),
                Ticket::Far {
                    network,
                    tile,
                    version,
                } => (
                    network,
                    Key::Far {
                        origin: tile.origin,
                        stride: tile.stride,
                        effective_stride,
                        revision: version.revision.to_string(),
                        mesh_revision: version.mesh_revision.to_string(),
                    },
                ),
            };
            ensure!(network.session == self.session && network.epoch == u64::from(f.network_epoch));
            let id = resources.len();
            ensure!(self.resident.insert(t, id).is_none());
            upload.push(id);
            resources.push(Resource {
                session: f.session,
                network_epoch: f.network_epoch,
                key,
                surfaces: self.geometry.terrain(mesh)?,
            });
        }
        Ok(upload)
    }
    fn batch(&self, upload: Vec<usize>, release: Vec<usize>) -> Result<Batch> {
        let id = |r: &exa_render_replay::coverage::Resident| {
            self.resident
                .get(&r.ticket)
                .copied()
                .context("missing resident")
        };
        let mut visible = self.display.visible().map(id).collect::<Result<Vec<_>>>()?;
        visible.extend(&self.gallery);
        let fallback = self
            .display
            .fallback()
            .iter()
            .map(id)
            .collect::<Result<_>>()?;
        Ok(Batch {
            upload,
            visible,
            fallback,
            release,
            coverage: report(&self.display),
            upload_triangles: 0,
            visible_triangles: 0,
        })
    }
}

pub fn compile(capture: &Path, gallery_dir: &Path, out: &Path) -> Result<()> {
    let start = Instant::now();
    let target = Path::new(env!("CARGO_MANIFEST_DIR"))
        .join("../target")
        .canonicalize()?;
    ensure!(
        out.parent()
            .context("output needs a parent")?
            .canonicalize()?
            .starts_with(target)
            && out.file_name().is_some(),
        "choose a new directory below this workspace's target"
    );
    let data = Dataset::load(capture)?;
    let capture_id = data.replay().recording().snapshot.id.clone();
    ensure!(
        data.index().samples.len() == 133
            && data.index().samples[1..=2]
                .iter()
                .all(|s| s.require == Some(exa_render_replay::Coverage::Full)),
        "expected a full R6 tour"
    );
    // load_gallery verifies the exact sidecar against the raw JSON and the A2 identity.
    let digest_path = gallery_dir.join("gallery.json.sha256");
    let mut digest = [0u8; 64];
    fs::File::open(&digest_path)?.read_exact(&mut digest)?;
    let gallery = data.load_gallery(gallery_dir)?;
    let mut checked = [0u8; 64];
    fs::File::open(digest_path)?.read_exact(&mut checked)?;
    ensure!(
        checked == digest && gallery.v5_enabled,
        "changed gallery digest or V5 disabled"
    );
    fs::create_dir(out)?;
    let mut timing = Vec::new();
    let load_us = start.elapsed().as_micros();
    let mut playback = data.replay().playback();
    let mut scene = data.cursor();
    let mut p = Planner::default();
    let mut frames = Vec::new();
    let mut resources = Vec::new();
    loop {
        let frame = match playback.step() {
            Step::Frame(f) => f,
            Step::Done => break,
            Step::Waiting(_) => bail!("unconfirmed gate"),
        };
        let tick = frame.tick;
        let sample = &data.index().samples[tick as usize];
        let state = &sample.state;
        ensure!(
            state.session == frame.stream.session
                && state.center == frame.stream.center
                && frame.pose == sample.key.pose
        );
        let pose = frame.pose;
        let mut f = Frame {
            tick,
            logical_ms: tick * 1000 / 30,
            sim_tick: frame.sim_tick.to_string(),
            clock_tick: frame.clock_tick.to_string(),
            authority_tick: sample.authority_tick.to_string(),
            clock_sync: state.clock_sync.to_string(),
            terrain_revision: state.terrain_revision.to_string(),
            name: sample.name.clone(),
            eye: pose.eye,
            yaw: pose.yaw,
            pitch: pose.pitch,
            fov_y_deg: pose.fov_y_deg,
            cut: frame.cut,
            center: state.center,
            session: state.session.try_into()?,
            network_epoch: state.epoch.try_into()?,
            replay_epoch: frame.stream.epoch.try_into()?,
            gate: frame.gate.map(|g| level(g.checkpoint.require)),
            edit: match sample.edit {
                Some(Change::Edit {
                    voxel,
                    before,
                    after,
                }) => Some(Edit {
                    voxel,
                    before,
                    after,
                }),
                None => None,
                _ => bail!("invalid edit"),
            },
            batches: Vec::new(),
        };
        let begin = Instant::now();
        scene.advance(tick)?;
        let decode_us = begin.elapsed().as_micros();
        let mut release = p.sync(&mut scene, &f)?;
        let (near_us, distant_us) = p
            .collect(&mut scene)
            .with_context(|| format!("meshing tick {tick}"))?;
        let plan = Instant::now();
        loop {
            let upload = p.complete(&f, &mut resources, &mut release)?;
            f.batches
                .push(p.batch(upload, std::mem::take(&mut release))?);
            ensure!(plan.elapsed() < TIMEOUT, "plan timeout at {tick}");
            if p.pending.is_empty() {
                break;
            }
        }
        if tick == gallery.key.tick {
            p.gallery = p
                .geometry
                .gallery(&gallery, &mut resources, f.session, f.network_epoch)?;
            f.batches.push(p.batch(p.gallery.clone(), Vec::new())?);
        }
        let r = p.display.report(Work::default());
        ensure!(
            r.staged == 0
                && r.outdated == 0
                && r.received == state.received
                && r.wanted == state.targets,
            "incomplete CPU at {tick}: {r:?}"
        );
        if let Some(g) = frame.gate {
            ensure!(
                playback.step() == Step::Waiting(g)
                    && playback.confirm(g, r.level.context("no coverage")?),
                "gate failed {tick} {r:?}"
            );
        }
        let plan_us = plan.elapsed().as_micros();
        timing.push(serde_json::json!({
            "tick":tick,"decode_us":decode_us,"near_us":near_us,"distant_us":distant_us,
            "plan_pack_us":plan_us,"total_us":begin.elapsed().as_micros()
        }));
        println!(
            "tick={tick} {} batches={} coverage={:?} near={} roots={} received={} bytes={}",
            f.name,
            f.batches.len(),
            r.level,
            r.near_current,
            r.roots_covered,
            r.received,
            p.geometry.bytes.len()
        );
        frames.push(f);
    }
    let changes = p.display.close();
    let close = p.release(changes)?;
    ensure!(p.resident.is_empty() && p.gallery.is_empty() && p.display.visible().next().is_none());
    let geometry = p.geometry.bytes;
    let mut m = Manifest {
        version: VERSION,
        capture: capture_id,
        gallery_sha256: std::str::from_utf8(&digest)?.to_owned(),
        viewport: [1280, 800],
        clip: [0.05, 2048.],
        hz: 30,
        front: "cw".into(),
        geometry_bytes: geometry.len(),
        geometry_sha256: sha256(&geometry),
        surfaces: p.geometry.surfaces,
        resources,
        frames: Vec::new(),
        close,
    };
    for b in frames.iter_mut().flat_map(|f| &mut f.batches) {
        b.upload_triangles = m.count(&b.upload, false)?;
        b.visible_triangles = m.count(&b.visible, true)?;
    }
    m.frames = frames;
    let json = serde_json::to_vec(&m)?;
    ensure!(json.len() <= MAX_JSON);
    fs::write(out.join("geometry.bin"), geometry)?;
    fs::write(out.join("scene.json"), &json)?;
    fs::write(
        out.join("cpu.json"),
        serde_json::to_vec_pretty(
            &serde_json::json!({"load_us":load_us,"frames":timing,"through_write_us":start.elapsed().as_micros()}),
        )?,
    )?;
    fs::write(out.join("scene.sha256"), sha256(&json))?;
    Ok(())
}
