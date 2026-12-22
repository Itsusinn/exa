//! Serialized world passes with a live simulation and GPU timestamps.
//! Keep screenshots and timestamp downloads outside the sampled intervals.
use super::*;
use crate::{
    actors::Actors,
    gpu::{WorldView, DEPTH},
};
use exa_native_client::{
    input::View,
    settings::{Antialiasing as Aa, Preset, Settings},
    weather::{Driver, Options},
};
use wgpu as w;

mod drops;
mod flight;
mod scene;
use scene::Workload;

const SIZE: [u32; 2] = [1280, 800];
const WARM: usize = 120;
const N: usize = 360;
const TOTAL: usize = N + WARM;
const STRIDE: u64 = w::QUERY_RESOLVE_BUFFER_ALIGNMENT;
const FEATURES: w::Features = w::Features::TIMESTAMP_QUERY
    .union(w::Features::TIMESTAMP_QUERY_INSIDE_ENCODERS)
    .union(w::Features::TEXTURE_ADAPTER_SPECIFIC_FORMAT_FEATURES);

fn sequence(control: bool) -> [Preset; 10] {
    use Preset::*;
    if control {
        [High; 10]
    } else {
        [
            High, Low, Medium, High, Ultra, Ultra, High, Medium, Low, High,
        ]
    }
}

fn summary(mut values: Vec<u64>) -> Result<serde_json::Value> {
    ensure!(values.len() == N && values.iter().all(|&v| v > 0));
    values.sort_unstable();
    let [p50, p95, p99] = [50, 95, 99].map(|p| values[p * N / 100]);
    let above = [2_000_000, 16_670_000, 33_300_000, 50_000_000, 100_000_000]
        .map(|threshold| values.iter().filter(|&&v| v > threshold).count());
    Ok(serde_json::json!({"count":N,"p50":p50,"p95":p95,"p99":p99,"max":values[N-1],"above":above}))
}

#[test]
fn directional_orders_and_strict_time_bins() -> Result<()> {
    let path = sequence(false);
    ensure!(path[..5].iter().eq(path[5..].iter().rev()));
    ensure!(sequence(true).iter().all(|p| *p == Preset::High));
    ensure!(summary(vec![0; N]).is_err() && summary(vec![1; N - 1]).is_err());
    let result = summary((1..=N).rev().map(|i| i as u64 * 1_000_000).collect())?;
    ensure!(result["above"] == serde_json::json!([358, 344, 327, 310, 260]));
    ensure!(result["p95"] == 343_000_000 && result["p99"] == 357_000_000);
    Ok(())
}

struct Meter {
    color: w::TextureView,
    depth: w::TextureView,
    stamps: w::QuerySet,
    times: w::Buffer,
    actors: Actors,
    workload: Workload,
    driver: Driver,
    previous: Instant,
    opts: Settings,
}

struct Row {
    begin: u128,
    step: u64,
    cpu: u64,
    complete: u64,
    section: usize,
    tiles: usize,
    roots: usize,
    visible: usize,
    instance: usize,
    shadow: usize,
    age: u32,
    actors: usize,
    actor_calls: usize,
    parts: usize,
    equipment_calls: usize,
    object_shadows: usize,
    drops: usize,
    item_calls: usize,
    item_shadows: usize,
}

impl Meter {
    fn new(r: &Renderer) -> Self {
        Self {
            color: diffuse::target(r, probe::COLOR),
            depth: diffuse::target(r, DEPTH),
            stamps: r.device.create_query_set(&w::QuerySetDescriptor {
                label: Some("scene time"),
                ty: w::QueryType::Timestamp,
                count: 2,
            }),
            times: r.device.create_buffer(&w::BufferDescriptor {
                label: Some("quality samples"),
                size: TOTAL as u64 * STRIDE,
                usage: w::BufferUsages::QUERY_RESOLVE | w::BufferUsages::COPY_SRC,
                mapped_at_creation: false,
            }),
            actors: Actors::new(true, true),
            workload: Workload::Forest,
            driver: Driver::default(),
            previous: Instant::now(),
            opts: Settings::default(),
        }
    }
    fn apply(&mut self, r: &mut Renderer, preset: Preset) -> Result<()> {
        self.opts.select(preset);
        let q = self.opts.quality();
        r.set_indirect(q.gi)?;
        r.set_shadows(Some(q.shadow))?;
        let n = match q.antialiasing {
            Aa::Msaa2 => 2,
            Aa::Msaa4 => 4,
            Aa::Fxaa => 1,
            _ => anyhow::bail!("Unexpected preset"),
        };
        r.set_msaa(n, SIZE)?;
        r.set_fxaa((n == 1).then_some(SIZE))?;
        Ok(())
    }
    fn sample(
        &mut self,
        t: &mut Trial,
        start: &Startup,
        name: &str,
        camera: Camera,
        index: usize,
    ) -> Result<Row> {
        let now = Instant::now();
        let delta = now.duration_since(self.previous).as_secs_f32();
        self.previous = now;
        let cut = t.step(name, 0.)?.context("Missing scene")?;
        let step = now.elapsed().as_nanos() as u64;
        ensure!(
            cut.near_current == 392
                && cut.guard_current == 81
                && at(t.game.frame().world.body.position, self.workload.site())
        );
        let r = &mut t.renderer;
        self.workload
            .animate(&mut self.actors, camera.eye, now, delta);
        let ready = r.indirect_ready(&t.game);
        let weather = self
            .driver
            .present(
                &t.game,
                Options {
                    features: &start.features,
                    settings: &self.opts,
                    focused: true,
                    menu_visible: false,
                    gi_ready: ready,
                },
                delta,
                None,
            )
            .context("No calendar")?;
        let seconds = now.duration_since(t.start).as_secs_f64();
        if let Workload::Drops(batch) = &mut self.workload {
            batch.sync(r, &cut, seconds)?;
        }
        r.set_weather(Some(&weather));
        r.set_water_surface(Some(&self.depth), seconds)?;
        let mut enc = r.device.create_command_encoder(&Default::default());
        enc.write_timestamp(&self.stamps, 0);
        let (draw, items, equipment) = r.encode_world(
            &mut enc,
            &self.color,
            &self.depth,
            WorldView {
                camera,
                seconds,
                size: SIZE,
                equipment: self.workload.machines(),
                actors: &self.actors,
            },
        )?;
        enc.write_timestamp(&self.stamps, 1);
        enc.resolve_query_set(&self.stamps, 0..2, &self.times, index as u64 * STRIDE);
        let submission_index = r.queue.submit([enc.finish()]);
        let cpu = now.elapsed().as_nanos() as u64;
        ensure!(submission_index.is_some());
        r.device.poll(w::PollType::Wait {
            submission_index,
            timeout: Some(Duration::from_secs(10)),
        })?;
        let complete = now.elapsed().as_nanos() as u64;
        r.faults.check()?;
        let s = &draw.shadows;
        let v = draw.vegetation;
        let q = self.opts.quality();
        let i = self.opts.preset() as usize;
        ensure!(draw.screen_contacts && draw.screen_reflections);
        ensure!(ready == q.gi && draw.indirect.active == ready && draw.samples == [1, 2, 4, 4][i]);
        ensure!(
            q.shadow.distance() == [48, 72, 100, 144][i]
                && s.layers == [2, 2, 4, 4][i]
                && s.resolution == [1024, 1024, 1536, 2048][i]
        );
        ensure!(q.particles.density() == [0.25, 0.5, 1., 1.][i] && draw.precipitation == [0; 3]);
        ensure!(draw.photo == draw.solid && draw.solid > 0 && draw.distant > 0);
        self.workload.verify(&draw, &equipment)?;
        if let Workload::Drops(batch) = &self.workload {
            batch.verify(&items, s.items, complete)?;
        } else {
            ensure!(items.calls == 0 && s.items == [0; 4]);
        }
        if index >= WARM {
            ensure!(
                draw.indirect.blend == if q.gi { 1. } else { 0. } && draw.indirect.uploads == 0
            );
        }
        Ok(Row {
            begin: now.duration_since(t.start).as_nanos(),
            step,
            cpu,
            complete,
            section: draw.solid - draw.distant,
            tiles: draw.distant,
            roots: cut.roots_covered,
            visible: v.calls,
            instance: v.submitted,
            shadow: s.terrain.iter().chain(&s.foliage).sum(),
            age: draw.indirect.frame,
            actors: draw.actors.total(),
            actor_calls: draw.actor_calls,
            parts: equipment.solid_parts,
            equipment_calls: equipment.solid_calls,
            object_shadows: s.machines.iter().chain(&s.figures).sum(),
            drops: items.drops,
            item_calls: items.calls,
            item_shadows: s.items.iter().sum(),
        })
    }

    fn phase(
        &mut self,
        t: &mut Trial,
        start: &Startup,
        name: &str,
        camera: Camera,
        preset: Preset,
    ) -> Result<f64> {
        let changing = Instant::now();
        self.apply(&mut t.renderer, preset)?;
        let config = changing.elapsed().as_micros();
        let mut rows = Vec::with_capacity(TOTAL);
        for i in 0..TOTAL {
            rows.push(
                self.sample(t, start, name, camera, i)
                    .with_context(|| format!("{name} frame {i}"))?,
            );
        }
        let bytes = t.reader.read(self.times.size(), |e, b| {
            e.copy_buffer_to_buffer(&self.times, 0, b, 0, self.times.size());
            Ok(())
        })?;
        let period = f64::from(t.renderer.queue.get_timestamp_period());
        ensure!(period.is_finite() && period > 0.);
        let mut file = File::create_new(t.out.join(format!("{name}.csv")))?;
        writeln!(file,"frame,begin_ns,stream_ns,cpu_ns,complete_ns,lo,hi,period_ns,gpu_ns,near,far,roots,leaf_calls,submitted,shadow_calls,age,actors,actor_calls,parts,equipment_calls,object_shadows,drops,item_calls,item_shadows")?;
        let mut series: [Vec<u64>; 5] = Default::default();
        let mut prev = 0;
        for (i, (row, ticks)) in rows
            .into_iter()
            .zip(bytes.as_chunks::<{ STRIDE as usize }>().0)
            .enumerate()
        {
            let lo = u64::from_le_bytes(ticks[..8].try_into()?);
            let hi = u64::from_le_bytes(ticks[8..16].try_into()?);
            ensure!(hi > lo);
            let gpu = ((hi - lo) as f64 * period).round() as u64;
            let Row {
                begin,
                step,
                cpu,
                complete,
                section,
                tiles,
                roots,
                visible,
                instance,
                shadow,
                age,
                actors,
                actor_calls,
                parts,
                equipment_calls,
                object_shadows,
                drops,
                item_calls,
                item_shadows,
            } = row;
            writeln!(file,"{i},{begin},{step},{cpu},{complete},{lo},{hi},{period},{gpu},{section},{tiles},{roots},{visible},{instance},{shadow},{age},{actors},{actor_calls},{parts},{equipment_calls},{object_shadows},{drops},{item_calls},{item_shadows}")?;
            if i >= WARM {
                for (column, value) in
                    series
                        .iter_mut()
                        .zip([step, cpu, gpu, complete, (begin - prev) as u64])
                {
                    column.push(value);
                }
            }
            prev = begin;
        }
        let [stream, cpu, gpu, complete, interval] = series.map(summary);
        let image = t.reader.capture(&t.out, name, SIZE, |enc, c, d| {
            let r = &mut t.renderer;
            let seconds = t.start.elapsed().as_secs_f64();
            r.set_water_surface(Some(d), seconds)?;
            r.encode_world(
                enc,
                c,
                d,
                WorldView {
                    camera,
                    seconds,
                    size: SIZE,
                    equipment: self.workload.machines(),
                    actors: &self.actors,
                },
            )?;
            Ok(())
        })?;
        let shade = diffuse::shade(&image);
        let report = serde_json::json!({"phase":name,"preset":format!("{preset:?}"),"config_us":config,"shade":shade,"stream":stream?,"cpu":cpu?,"gpu":gpu?,"complete":complete?,"interval":interval?});
        writeln!(t.images, "{report}")?;
        eprintln!(
            "{name} shade={shade:.2} gpu={} total={}",
            report["gpu"]["p50"], report["interval"]["p50"]
        );
        Ok(shade)
    }
}

fn run(control: bool, full: bool) -> Result<()> {
    sandbox_with("EXA_M11A_DIR", FEATURES, |t, start| {
        let before = Instant::now();
        t.renderer.prepare_msaa()?;
        eprintln!("Prepared MSAA programs in {:?}", before.elapsed());
        t.login()?;
        t.command("/fly on")?;
        t.wait("flight", 10, |g, _| g.frame().world.flying)?;
        t.teleport("grove", diffuse::SITE, false)?;
        if full {
            t.wait("full", 160, |_, r| {
                r.level == Some(Coverage::Full)
                    && r.roots_covered == 81
                    && r.uploaded == 581
                    && r.outdated == 0
            })?;
        }
        let mut camera = t.game.camera().context("Missing camera")?;
        camera.view = View {
            yaw: 0.,
            pitch: -0.24,
        };
        ensure!(at(camera.eye, [-191.5, 38.58, 11.5]));
        probe::settle(&mut t.renderer, camera, std::io::stderr())?;
        let mut meter = Meter::new(&t.renderer);
        let mut first = None;
        for (i, preset) in sequence(control).into_iter().enumerate() {
            let phase = format!("{i:02}-{preset:?}");
            let shade = meter.phase(t, start, &phase, camera, preset)?;
            if full {
                ensure!(t
                    .step("verify", 0.)?
                    .is_some_and(|r| r.level == Some(Coverage::Full)
                        && r.roots_covered == 81
                        && r.uploaded == 581
                        && r.outdated == 0));
            }
            if preset == Preset::High {
                ensure!((shade - *first.get_or_insert(shade)).abs() < 3.);
            }
        }
        Ok(())
    })
}

#[test]
#[ignore = "Requires a fresh sandbox, EXA_M11A_DIR and exclusive Vulkan with timestamps"]
fn forest_presets() -> Result<()> {
    run(false, false)
}

#[test]
#[ignore = "Requires a fresh sandbox, EXA_M11A_DIR and exclusive Vulkan with timestamps"]
fn forest_control() -> Result<()> {
    run(true, false)
}

#[test]
#[ignore = "Requires a fresh sandbox, EXA_M11A_DIR and exclusive Vulkan with timestamps"]
fn forest_full() -> Result<()> {
    run(false, true)
}
