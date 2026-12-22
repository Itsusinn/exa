//! Compare the three foliage paths on one frozen terrain publication per site.
//! Serialize submissions to measure completion, not swap-chain throughput.
use super::*;
use crate::gpu::DEPTH;
use wgpu as w;

const N: usize = 96;
const STRIDE: u64 = w::QUERY_RESOLVE_BUFFER_ALIGNMENT;

struct Bench {
    color: w::TextureView,
    depth: w::TextureView,
    stamps: w::QuerySet,
    times: w::Buffer,
    actors: Actors,
}

fn target(r: &Renderer, format: w::TextureFormat) -> w::TextureView {
    r.device
        .create_texture(&w::TextureDescriptor {
            label: Some("vegetation timing"),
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
}

impl Bench {
    fn new(r: &Renderer) -> Self {
        Self {
            color: target(r, probe::COLOR),
            depth: target(r, DEPTH),
            stamps: r.device.create_query_set(&w::QuerySetDescriptor {
                label: Some("world encoding"),
                ty: w::QueryType::Timestamp,
                count: 2,
            }),
            times: r.device.create_buffer(&w::BufferDescriptor {
                label: Some("frame timestamps"),
                size: 2 * N as u64 * STRIDE,
                usage: w::BufferUsages::QUERY_RESOLVE | w::BufferUsages::COPY_SRC,
                mapped_at_creation: false,
            }),
            actors: Actors::new(true, true),
        }
    }

    fn run(&self, t: &mut Trial, base: Camera, name: &str, moving: bool) -> Result<()> {
        let r = &mut t.renderer;
        let period = f64::from(r.queue.get_timestamp_period());
        ensure!(period > 0.);
        let mut data = Vec::with_capacity(2 * N);
        let enabled = r.material.options.vegetation;
        for i in 0..2 * N {
            let mut camera = base;
            if moving {
                camera.eye[0] += 2. * (std::f32::consts::TAU * (i % N) as f32 / N as f32).sin();
            }
            let start = Instant::now();
            let mut encoder = r.device.create_command_encoder(&Default::default());
            let seconds = i as f64 / 60.;
            r.set_water_surface(Some(&self.depth), seconds)?;
            encoder.write_timestamp(&self.stamps, 0);
            let (draw, _, _) = r.encode_world(
                &mut encoder,
                &self.color,
                &self.depth,
                WorldView {
                    camera,
                    size: SIZE,
                    seconds,
                    equipment: false,
                    actors: &self.actors,
                },
            )?;
            encoder.write_timestamp(&self.stamps, 1);
            encoder.resolve_query_set(&self.stamps, 0..2, &self.times, i as u64 * STRIDE);
            let submission_index = r.queue.submit([encoder.finish()]);
            let cpu = start.elapsed().as_nanos();
            ensure!(submission_index.is_some());
            r.device.poll(w::PollType::Wait {
                submission_index,
                timeout: Some(Duration::from_secs(10)),
            })?;
            let end = start.elapsed().as_nanos();
            r.faults.check()?;
            let v = draw.vegetation;
            ensure!(draw.photo == draw.solid && draw.photo > 0);
            ensure!(v.uploads <= 6 && v.instances <= 16384 && v.batches <= 512 && !v.capped);
            if enabled {
                ensure!(v.calls > 0 && v.submitted >= v.calls);
                if i >= N && !moving {
                    ensure!(v.uploads == 0 && v.pending == 0);
                }
            } else {
                ensure!(v == Default::default())
            }
            data.push((cpu, end, camera.eye[0], v, draw.solid, draw.water));
        }
        // Read timestamps only after all 192 submissions have finished.
        let bytes = t.reader.read(self.times.size(), |e, b| {
            e.copy_buffer_to_buffer(&self.times, 0, b, 0, self.times.size());
            Ok(())
        })?;
        let mut series = [Vec::new(), Vec::new(), Vec::new()];
        let mut file = File::create_new(t.out.join(format!("{name}.csv")))?;
        writeln!(file,"index,x,cpu_ns,complete_ns,begin_tick,end_tick,period_ns,gpu_ns,uploads,pending,batches,instances,calls,submitted,solid,water")?;
        for (i, (row, (cpu, end, x, v, solid, water))) in bytes
            .as_chunks::<{ STRIDE as usize }>()
            .0
            .iter()
            .zip(data)
            .enumerate()
        {
            let lo = u64::from_le_bytes(row[..8].try_into()?);
            let hi = u64::from_le_bytes(row[8..16].try_into()?);
            ensure!(hi > lo);
            let gpu = ((hi - lo) as f64 * period).round() as u128;
            writeln!(
                file,
                "{i},{x},{cpu},{end},{lo},{hi},{period},{gpu},{},{},{},{},{},{},{solid},{water}",
                v.uploads, v.pending, v.batches, v.instances, v.calls, v.submitted
            )?;
            if i >= N {
                for (samples, value) in series.iter_mut().zip([cpu, gpu, end]) {
                    samples.push(value);
                }
            }
        }
        let results = series.map(|mut s| {
            s.sort_unstable();
            [s[47], s[91], s[95]]
        });
        eprintln!("Nanoseconds {name} cpu/gpu/complete p50/p95/max {results:?}");
        Ok(())
    }
}

fn shift(t: &mut Trial, cam: Camera) -> Result<()> {
    let mut images = Vec::new();
    for (i, n) in [0, 1, 2, 3, 2, 1, 0].into_iter().enumerate() {
        let mut camera = cam;
        camera.eye[0] += 0.08 * n as f32;
        settle(t, camera)?;
        let data = capture(t, &format!("step-{i}"), camera, 0.)?;
        if i > 0 {
            ensure!(images.last() != Some(&data), "No parallax")
        }
        if i > 3 {
            ensure!(images[n] == data, "Static return drift at {i}")
        }
        images.push(data);
    }
    Ok(())
}

#[test]
#[ignore = "Requires Vulkan timestamp queries, EXA_M10N_DIR and a fresh local sandbox"]
fn stationary_and_moving() -> Result<()> {
    let features = w::Features::TIMESTAMP_QUERY | w::Features::TIMESTAMP_QUERY_INSIDE_ENCODERS;
    sandbox_with("EXA_M10N_DIR", features, |t, _| {
        t.login()?;
        t.command("/fly on")?;
        t.wait("flight", 10, |g, _| g.frame().world.flying)?;
        let bench = Bench::new(&t.renderer);
        for (site, point) in [("desert", DESERT), ("grove", FOREST)] {
            t.teleport(site, point, false)?;
            let camera = pose(site, point);
            for (mode, vegetation, v4) in [
                ("v2", false, false),
                ("v3", true, false),
                ("v4", true, true),
            ] {
                t.renderer.set_material_options(MaterialOptions {
                    vegetation,
                    v4,
                    ..Default::default()
                });
                settle(t, camera)?;
                for (label, moving) in [("still", false), ("moving", true)] {
                    bench.run(t, camera, &format!("{site}-{mode}-{label}"), moving)?;
                }
            }
            if site == "grove" {
                shift(t, camera)?
            }
        }
        Ok(())
    })
}
