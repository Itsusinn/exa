use super::*;
use std::{
    fs::File,
    io::Write,
    time::{Duration, Instant},
};

const WARM: usize = 96;
const N: usize = 64;
const STRIDE: u64 = w::QUERY_RESOLVE_BUFFER_ALIGNMENT;

pub(super) struct Meter {
    query: w::QuerySet,
    stamps: w::Buffer,
    scene: w::TextureView,
    depth: w::TextureView,
    actors: Actors,
    reader: probe::Reader,
}

impl Meter {
    pub(super) fn new(r: &Renderer) -> Self {
        let target = |format| {
            r.device
                .create_texture(&w::TextureDescriptor {
                    label: Some("lighting profiles"),
                    size: w::Extent3d {
                        width: SIZE[0],
                        height: SIZE[1],
                        depth_or_array_layers: 1,
                    },
                    mip_level_count: 1,
                    sample_count: 1,
                    dimension: w::TextureDimension::D2,
                    format,
                    usage: w::TextureUsages::RENDER_ATTACHMENT | w::TextureUsages::TEXTURE_BINDING,
                    view_formats: &[],
                    texture_binding_view_dimension: None,
                })
                .create_view(&Default::default())
        };
        Self {
            scene: target(probe::COLOR),
            depth: target(DEPTH),
            query: r.device.create_query_set(&w::QuerySetDescriptor {
                label: Some("light sampling"),
                ty: w::QueryType::Timestamp,
                count: 2,
            }),
            stamps: r.device.create_buffer(&w::BufferDescriptor {
                label: Some("profile times"),
                size: N as u64 * STRIDE,
                usage: B::QUERY_RESOLVE | B::COPY_SRC,
                mapped_at_creation: false,
            }),
            actors: Actors::new(true, true),
            reader: probe::Reader::new(r),
        }
    }

    fn encode(
        &self,
        r: &mut Renderer,
        encoder: &mut w::CommandEncoder,
        c: &w::TextureView,
        d: &w::TextureView,
        view: Pose,
    ) -> Result<()> {
        r.set_water_surface(Some(d), 0.)?;
        let (draw, _, machines) = r.encode_world(
            encoder,
            c,
            d,
            WorldView {
                camera: view.camera,
                size: SIZE,
                actors: &self.actors,
                equipment: view.devices,
                seconds: 0.,
            },
        )?;
        ensure!(draw.samples == 4 && draw.screen_contacts && draw.screen_reflections == view.ssr);
        ensure!(draw.shadows.layers == 4 && draw.indirect.active == view.gi);
        ensure!(machines.preview_parts == 0 && (machines.solid_parts > 0) == view.devices);
        Ok(())
    }

    fn frame(&self, r: &mut Renderer, view: Pose, index: Option<usize>) -> Result<[u128; 2]> {
        let now = Instant::now();
        let mut encoder = r.device.create_command_encoder(&Default::default());
        if index.is_some() {
            encoder.write_timestamp(&self.query, 0);
        }
        self.encode(r, &mut encoder, &self.scene, &self.depth, view)?;
        if let Some(i) = index {
            encoder.write_timestamp(&self.query, 1);
            encoder.resolve_query_set(&self.query, 0..2, &self.stamps, i as u64 * STRIDE);
        }
        let submission_index = r.queue.submit([encoder.finish()]);
        let cpu = now.elapsed().as_nanos();
        ensure!(submission_index.is_some());
        r.device.poll(w::PollType::Wait {
            submission_index,
            timeout: Some(Duration::from_secs(10)),
        })?;
        r.faults.check()?;
        Ok([cpu, now.elapsed().as_nanos()])
    }

    pub(super) fn capture(
        &self,
        r: &mut Renderer,
        view: Pose,
        out: &Path,
        name: &str,
    ) -> Result<Vec<u8>> {
        self.reader
            .capture(out, name, SIZE, |enc, c, d| self.encode(r, enc, c, d, view))
    }

    pub(super) fn advance(&self, r: &mut Renderer, view: Pose, n: usize) -> Result<()> {
        for _ in 0..n {
            self.frame(r, view, None)?;
        }
        Ok(())
    }

    pub(super) fn measure(
        &self,
        r: &mut Renderer,
        view: Pose,
        out: &Path,
        name: &str,
    ) -> Result<Vec<u8>> {
        self.advance(r, view, WARM)?;
        let mut rows = Vec::with_capacity(N);
        for i in 0..N {
            rows.push(self.frame(r, view, Some(i))?);
        }
        let raw = self.reader.read(self.stamps.size(), |enc, b| {
            enc.copy_buffer_to_buffer(&self.stamps, 0, b, 0, self.stamps.size());
            Ok(())
        })?;
        let period = f64::from(r.queue.get_timestamp_period());
        ensure!(period.is_finite() && period > 0.);
        let mut file = File::create_new(out.join(format!("{name}.csv")))?;
        writeln!(
            file,
            "index,encode_submit_ns,complete_ns,begin,end,period_ns,gpu_ns"
        )?;
        let mut gpu = Vec::with_capacity(N);
        for (i, ([cpu, total], t)) in rows
            .into_iter()
            .zip(raw.as_chunks::<{ STRIDE as usize }>().0)
            .enumerate()
        {
            let begin = u64::from_le_bytes(t[..8].try_into()?);
            let end = u64::from_le_bytes(t[8..16].try_into()?);
            ensure!(end > begin && total >= cpu && cpu > 0);
            let ns = ((end - begin) as f64 * period).round() as u64;
            ensure!(ns > 0);
            writeln!(file, "{i},{cpu},{total},{begin},{end},{period},{ns}")?;
            gpu.push(ns);
        }
        ensure!(gpu.len() == N);
        gpu.sort_unstable();
        eprintln!(
            "{name} GPU ns median={} p95={} max={}",
            gpu[32], gpu[60], gpu[63]
        );
        self.capture(r, view, out, name)
    }
}
