//! Isolated paced rendering. The server and input clocks stay live during turns.
use super::*;
use exa_native_client::input::{Button, Capture, Edge, Event, Key};

mod route;

struct Flight<'a> {
    t: &'a mut Trial,
    start: &'a Startup,
    meter: Meter,
    generation: u64,
    source: u64,
    last: Instant,
    interval: Duration,
    frames: File,
}

impl Flight<'_> {
    fn capture(&mut self) -> Result<()> {
        let game = &mut self.t.game;
        let _ = game.focus(true);
        ensure!(game.capture() != Capture::Captured);
        for edge in [Edge::Press, Edge::Release] {
            let e = game.event(Event::Button(Button::Left, edge), false);
            ensure!(e.intent.is_none() && e.dispatch.is_none());
        }
        ensure!(game.capture() == Capture::Captured);
        let view = game.camera().context("Missing camera")?.view;
        let _ = game.event(
            Event::Motion {
                dx: -f64::from(view.yaw) / 0.0025,
                dy: (f64::from(view.pitch) + 0.55) / 0.0025,
            },
            false,
        );
        Ok(())
    }

    fn move_keys(&mut self, right: bool, edge: Edge) -> Result<()> {
        for key in [if right { Key::D } else { Key::A }, Key::CtrlLeft] {
            let effect = self.t.game.event(
                Event::Key {
                    physical: key,
                    logical: key,
                    edge,
                    modifiers: Default::default(),
                },
                false,
            );
            ensure!(effect.intent.is_none() && effect.dispatch.is_none());
        }
        Ok(())
    }

    fn frame(&mut self, stage: &str) -> Result<Report> {
        let remaining = self.interval.saturating_sub(self.last.elapsed());
        if remaining > Duration::from_millis(1) {
            thread::sleep(remaining - Duration::from_millis(1));
        }
        while self.last.elapsed() < self.interval {
            std::hint::spin_loop();
        }
        let now = Instant::now();
        let elapsed = now.duration_since(self.last);
        let delta = elapsed.as_secs_f32().min(0.1);
        self.last = now;
        let t = &mut self.t;
        let report = t.step(stage, delta)?.context("Terrain stream lost")?;
        let streamed = now.elapsed();
        let frame = t.game.frame();
        ensure!(
            frame.generation == self.generation
                && frame.frontier_source == Some(self.source)
                && frame.connected
                && frame.world.ready
                && frame.world.flying
                && frame.local_running
        );
        let camera = t.game.camera().context("Missing flight camera")?;
        ensure!(camera.view.yaw.cos() > 0.99999 && (camera.view.pitch + 0.55).abs() < 1e-5);
        ensure!(t.game.capture() == Capture::Captured);
        let r = &mut t.renderer;
        let m = &mut self.meter;
        let ready = r.indirect_ready(&t.game);
        let weather = m
            .driver
            .present(
                &t.game,
                Options {
                    features: &self.start.features,
                    settings: &m.opts,
                    focused: true,
                    menu_visible: false,
                    gi_ready: ready,
                },
                delta,
                None,
            )
            .context("Calendar missing")?;
        let seconds = now.duration_since(t.start).as_secs_f64();
        r.set_weather(Some(&weather));
        r.set_water_surface(Some(&m.depth), seconds)?;
        let mut encoder = r.device.create_command_encoder(&Default::default());
        encoder.write_timestamp(&m.stamps, 0);
        let (draw, _, _) = r.encode_world(
            &mut encoder,
            &m.color,
            &m.depth,
            WorldView {
                camera,
                seconds,
                size: SIZE,
                equipment: false,
                actors: &m.actors,
            },
        )?;
        encoder.write_timestamp(&m.stamps, 1);
        encoder.resolve_query_set(&m.stamps, 0..2, &m.times, 0);
        ensure!(r.queue.submit([encoder.finish()]).is_some());
        let submitted = now.elapsed();
        let bytes = t.reader.read(16, |e, b| {
            e.copy_buffer_to_buffer(&m.times, 0, b, 0, 16);
            Ok(())
        })?;
        let complete = now.elapsed();
        let lo = u64::from_le_bytes(bytes[..8].try_into()?);
        let hi = u64::from_le_bytes(bytes[8..].try_into()?);
        ensure!(
            hi > lo && complete < Duration::from_millis(500),
            "Slow or invalid submission: {complete:?}"
        );
        let gpu = ((hi - lo) as f64 * f64::from(r.queue.get_timestamp_period())).round() as u64;
        ensure!(
            gpu > 0
                && draw.samples == 4
                && draw.shadows.layers == 4
                && draw.shadows.resolution == 1536
        );
        let v = draw.vegetation;
        ensure!(v.instances <= 16384 && v.batches <= 512 && v.uploads <= 6);
        ensure!(draw.indirect.active == ready);
        let fields = [
            elapsed.as_nanos(),
            streamed.as_nanos(),
            submitted.as_nanos(),
            complete.as_nanos(),
        ];
        writeln!(
            self.frames,
            "{stage},{},{},{},{},{},{},{lo},{hi},{gpu},{},{},{},{},{},{},{}",
            t.index,
            now.duration_since(t.start).as_nanos(),
            fields[0],
            fields[1],
            fields[2],
            fields[3],
            draw.solid,
            draw.distant,
            v.instances,
            v.batches,
            v.pending,
            draw.indirect.frame,
            r.terrain().residents()
        )?;
        Ok(report)
    }

    fn recovered(&self, report: &Report) -> bool {
        let world = self.t.game.frame().world;
        guard(report)
            && report.near_current == 392
            && report.guard_current == 81
            && world.distant.center == exa_protocol::column_at(world.body.position)
            && self.t.renderer.indirect_ready(&self.t.game)
    }

    fn mark(&mut self, stage: &str) -> Result<()> {
        let t = &mut self.t;
        let scene = t.game.frame().world;
        let row = serde_json::json!({"phase":stage,"frame":t.index,
            "elapsed_us":t.start.elapsed().as_micros(),"position":scene.body.position,
            "authority":scene.authoritative_body().position,"tick":scene.online().and_then(|s|s.tick()),
            "generation":self.generation,"source":self.source,"epoch":scene.distant.epoch,
            "installed":t.installed,"residents":t.renderer.terrain().residents()});
        writeln!(t.images, "{row}")?;
        self.frames.flush()?;
        t.images.flush()?;
        eprintln!("{row}");
        Ok(())
    }
}

fn run(kind: route::Route) -> Result<()> {
    sandbox_with("EXA_M11E_DIR", FEATURES, |t, start| {
        if kind == route::Route::Long {
            t.limit = Duration::from_secs(1200);
        }
        t.renderer.prepare_msaa()?;
        let mut meter = Meter::new(&t.renderer);
        meter.apply(&mut t.renderer, Preset::High)?;
        let mut frames = File::create_new(t.out.join("flight.csv"))?;
        writeln!(frames,"stage,frame,begin_ns,interval_ns,stream_ns,submit_ns,complete_ns,lo,hi,gpu_ns,solid,far,plants,batches,pending,age,resident")?;
        let interval = Duration::from_secs_f64(1. / f64::from(kind.hz()));
        eprintln!(
            "Flight cap={} Hz, period={} ns",
            kind.hz(),
            t.renderer.queue.get_timestamp_period()
        );
        t.login()?;
        let identity = std::fs::read(t.out.join("client.uuid"))?;
        let f = t.game.frame();
        let generation = f.generation;
        let source = f.frontier_source.context("Missing session source")?;
        ensure!(t.installed.iter().all(|&n| n > 0));
        let mut flight = Flight {
            t,
            start,
            meter,
            generation,
            source,
            last: Instant::now(),
            interval,
            frames,
        };
        flight.play(kind, false)?;
        let old = flight.t.installed;
        let _ = flight.t.game.start(start, settings::Mode::Sandbox)?;
        flight.t.wait("rejoin", 90, |g, r| {
            guard(r)
                && g.frame().generation > generation
                && g.frame().frontier_source.is_some_and(|v| v != source)
        })?;
        ensure!(std::fs::read(flight.t.out.join("client.uuid"))? == identity);
        ensure!(flight
            .t
            .installed
            .iter()
            .zip(old)
            .all(|(&new, old)| new > old));
        let f = flight.t.game.frame();
        flight.generation = f.generation;
        flight.source = f.frontier_source.context("Missing new source")?;
        flight.play(kind, true)
    })
}

#[test]
#[ignore = "Requires fresh EXA_M11E_DIR and exclusive Vulkan with timestamps"]
fn streaming_performance() -> Result<()> {
    run(route::Route::Stream)
}

#[test]
#[ignore = "Requires fresh EXA_M11E_DIR and exclusive Vulkan with timestamps"]
fn stability_smoke() -> Result<()> {
    run(route::Route::Smoke)
}

#[test]
#[ignore = "Requires fresh EXA_M11E_DIR and exclusive Vulkan for a ten-minute flight"]
fn stability_long() -> Result<()> {
    run(route::Route::Long)
}
