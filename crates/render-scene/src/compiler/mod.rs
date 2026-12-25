//! Only this binary feature links the production client, capture and replay crates.
mod geometry;
mod timing;
use anyhow::{bail, ensure, Context, Result};
use exa_client::{distant::Mesher, mesh::TerrainMesh, presentation};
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
use timing::{BatchCost, FrameCost, JobCost, Outcome, Polls};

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
    pending: BTreeMap<Ticket, (TerrainMesh, u16, usize)>,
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
    fn stage(
        &mut self,
        t: Ticket,
        mesh: TerrainMesh,
        effective: u16,
        index: usize,
    ) -> Result<Outcome> {
        match self.display.stage(t, mesh.vertex_count()) {
            Ok(()) => ensure!(self.pending.insert(t, (mesh, effective, index)).is_none()),
            Err(StageError::Duplicate) => return Ok(Outcome::Duplicate),
            Err(StageError::Stale) => return Ok(Outcome::Stale),
            Err(StageError::OverBudget) => bail!("over budget {t:?}"),
        }
        Ok(Outcome::Staged)
    }
    fn collect(&mut self, scene: &mut Scene<'_>, cost: &mut FrameCost) -> Result<()> {
        let start = Instant::now();
        for (origin, t) in self.display.pending_near().collect::<Vec<_>>() {
            let call = Instant::now();
            let mut water = Default::default();
            let solid = presentation::terrain_sections(
                scene.model(),
                origin,
                Some(&mut water),
                |_, _, _, _| {},
            );
            let mesh = TerrainMesh { solid, water };
            let mut job = JobCost::near(call.elapsed(), mesh.vertex_count());
            let stage = Instant::now();
            job.outcome = self.stage(t, mesh, 1, cost.jobs.len())?;
            job.stage_ns = stage.elapsed().as_nanos();
            cost.jobs.push(job);
            ensure!(start.elapsed() < TIMEOUT, "near timeout");
        }
        cost.near_us = start.elapsed().as_micros();
        let discarded = self.far.discarded;
        let mut polls = Polls::default();
        let start = Instant::now();
        let mut window = start;
        while !scene.model().distant.dirty.is_empty() || self.far.in_flight() || self.far.ready() {
            let call = Instant::now();
            let result = scene.take_distant(&mut self.far);
            polls.take_ns += call.elapsed().as_nanos();
            polls.calls += 1;
            if let Some(r) = result {
                let mut job = JobCost::far(window.elapsed(), &r, std::mem::take(&mut polls));
                let stage = Instant::now();
                let k = r.key;
                job.outcome = self.stage(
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
                    cost.jobs.len(),
                )?;
                job.stage_ns = stage.elapsed().as_nanos();
                cost.jobs.push(job);
                window = Instant::now();
            } else {
                let sleep = Instant::now();
                std::thread::sleep(Duration::from_micros(200));
                polls.record_sleep(sleep.elapsed());
            }
            if let Some(e) = self.far.error() {
                bail!("{e}")
            }
            ensure!(start.elapsed() < TIMEOUT, "distant timeout");
        }
        ensure!(self.far.error().is_none() && self.display.pending_near().next().is_none());
        cost.distant_us = start.elapsed().as_micros();
        cost.tail = polls;
        cost.discarded = self.far.discarded - discarded;
        Ok(())
    }
    fn complete(
        &mut self,
        f: &Frame,
        resources: &mut Vec<Resource>,
        release: &mut Vec<usize>,
        jobs: &mut [JobCost],
        batch: &mut BatchCost,
    ) -> Result<Vec<usize>> {
        // Sort only tickets admitted together by B1. No victim or slot may be promised twice.
        let admit = Instant::now();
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
        batch.admit_ns = admit.elapsed().as_nanos();
        let publish = Instant::now();
        let changes = self
            .display
            .complete(allowed.tickets.iter().copied(), f.logical_ms.into());
        ensure!(changes.installed == allowed.tickets, "partial handoff");
        release.extend(self.release(changes)?);
        batch.publish_ns = publish.elapsed().as_nanos();
        let mut upload = Vec::new();
        for t in allowed.tickets {
            let (mesh, effective_stride, index) =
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
            let job = &mut jobs[index];
            job.id = Some(id);
            let pack = Instant::now();
            let surfaces = self.geometry.terrain(mesh, &mut job.encoding)?;
            job.encoding.terrain_ns = pack.elapsed().as_nanos();
            resources.push(Resource {
                session: f.session,
                network_epoch: f.network_epoch,
                key,
                surfaces,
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
        .join("../../target")
        .canonicalize()?;
    ensure!(
        out.parent()
            .context("output needs a parent")?
            .canonicalize()?
            .starts_with(target)
            && out.file_name().is_some(),
        "choose a new directory below this workspace's target"
    );
    let load = Instant::now();
    let data = Dataset::load(capture)?;
    let recording = data.replay().recording();
    let (version, source) = match (recording.version, recording.protocol) {
        (1, 35) | (2, 36) => (LEGACY_VERSION, None),
        (3, 37) => (
            VERSION,
            Some(ReplaySource {
                a2_version: recording.version,
                protocol: recording.protocol,
                collector_sha256: recording
                    .collector_sha256
                    .clone()
                    .context("missing collector")?,
                sim_tick: recording.snapshot.sim_tick.to_string(),
                clock_tick: recording.snapshot.clock_tick.to_string(),
            }),
        ),
        _ => bail!("unsupported A2 recording"),
    };
    ensure!(
        data.index().samples.len() == 133
            && data.index().samples[1..=2]
                .iter()
                .all(|s| s.require == Some(exa_render_replay::Coverage::Full)),
        "expected a full R6 tour"
    );
    let capture_ns = load.elapsed().as_nanos();
    let load = Instant::now();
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
    let gallery_load_ns = load.elapsed().as_nanos();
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
            frame_tick: state.frame.map(|stamp| stamp.tick.to_string()),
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
        let mut cost = FrameCost {
            tick,
            message_end: sample.end,
            ..FrameCost::default()
        };
        let begin = Instant::now();
        scene.advance(tick)?;
        cost.decode_us = begin.elapsed().as_micros();
        let sync = Instant::now();
        let mut release = p.sync(&mut scene, &f)?;
        cost.sync_ns = sync.elapsed().as_nanos();
        p.collect(&mut scene, &mut cost)
            .with_context(|| format!("meshing tick {tick}"))?;
        let plan = Instant::now();
        loop {
            let mut batch = BatchCost::default();
            let upload =
                p.complete(&f, &mut resources, &mut release, &mut cost.jobs, &mut batch)?;
            let snapshot = Instant::now();
            f.batches
                .push(p.batch(upload, std::mem::take(&mut release))?);
            batch.snapshot_ns = snapshot.elapsed().as_nanos();
            cost.batches.push(batch);
            ensure!(plan.elapsed() < TIMEOUT, "plan timeout at {tick}");
            if p.pending.is_empty() {
                break;
            }
        }
        if tick == gallery.key.tick {
            let assembly = Instant::now();
            p.gallery = p
                .geometry
                .gallery(&gallery, &mut resources, f.session, f.network_epoch)?;
            let gallery_ns = assembly.elapsed().as_nanos();
            let snapshot = Instant::now();
            f.batches.push(p.batch(p.gallery.clone(), Vec::new())?);
            cost.batches.push(BatchCost {
                gallery_ns,
                snapshot_ns: snapshot.elapsed().as_nanos(),
                ..BatchCost::default()
            });
        }
        let gate = Instant::now();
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
        cost.gate_report_ns = gate.elapsed().as_nanos();
        cost.plan_pack_us = plan.elapsed().as_micros();
        cost.total_us = begin.elapsed().as_micros();
        timing.push(cost);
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
    let closing = Instant::now();
    let changes = p.display.close();
    let close = p.release(changes)?;
    ensure!(p.resident.is_empty() && p.gallery.is_empty() && p.display.visible().next().is_none());
    let close_ns = closing.elapsed().as_nanos();
    let geometry = p.geometry.bytes;
    let hash = Instant::now();
    let geometry_sha256 = sha256(&geometry);
    let geometry_hash_ns = hash.elapsed().as_nanos();
    let mut m = Manifest {
        version,
        source,
        capture: recording.snapshot.id.clone(),
        gallery_sha256: std::str::from_utf8(&digest)?.to_owned(),
        viewport: [1280, 800],
        clip: [0.05, 2048.],
        hz: 30,
        front: "cw".into(),
        geometry_bytes: geometry.len(),
        geometry_sha256,
        surfaces: p.geometry.surfaces,
        resources,
        frames: Vec::new(),
        close,
    };
    let counts = Instant::now();
    for b in frames.iter_mut().flat_map(|f| &mut f.batches) {
        b.upload_triangles = m.count(&b.upload, false)?;
        b.visible_triangles = m.count(&b.visible, true)?;
    }
    m.frames = frames;
    let counts_ns = counts.elapsed().as_nanos();
    let encode = Instant::now();
    let json = serde_json::to_vec(&m)?;
    ensure!(json.len() <= MAX_JSON);
    let scene_encode_ns = encode.elapsed().as_nanos();
    let write = Instant::now();
    fs::write(out.join("geometry.bin"), geometry)?;
    let geometry_write_ns = write.elapsed().as_nanos();
    let write = Instant::now();
    fs::write(out.join("scene.json"), &json)?;
    let scene_write_ns = write.elapsed().as_nanos();
    let through_write_us = start.elapsed().as_micros();
    let hash = Instant::now();
    let scene_sha256 = sha256(&json);
    let scene_hash_ns = hash.elapsed().as_nanos();
    let diagnostic = Instant::now();
    fs::write(
        out.join("cpu.json"),
        serde_json::to_vec_pretty(&serde_json::json!({
            "capture": m.capture, "gallery_sha256":m.gallery_sha256,
            "scene_sha256":scene_sha256,"geometry_sha256":m.geometry_sha256,
            "load_us":load_us,"capture_ns":capture_ns,"gallery_load_ns":gallery_load_ns,
            "frames":timing,"through_write_us":through_write_us,
            "close_ns":close_ns,"geometry_hash_ns":geometry_hash_ns,"counts_ns":counts_ns,
            "scene_encode_ns":scene_encode_ns,"geometry_write_ns":geometry_write_ns,
            "scene_write_ns":scene_write_ns,"scene_hash_ns":scene_hash_ns
        }))?,
    )?;
    let cpu_write_ns = diagnostic.elapsed().as_nanos();
    let sidecar = Instant::now();
    fs::write(out.join("scene.sha256"), scene_sha256)?;
    println!(
        "cpu_write_ns={cpu_write_ns} sidecar_write_ns={}",
        sidecar.elapsed().as_nanos()
    );
    Ok(())
}
