//! The forest lighting transition uses a live calendar and a fixed survey view.
use super::*;
use crate::{
    actors::Actors,
    gpu::{WorldView, DEPTH},
};
use exa_native_client::{
    input::View,
    settings::{Preset, Quality, Settings, Shadow},
    weather::{Driver, Options},
};
use wgpu as w;

pub(super) const SITE: [f32; 3] = [-191.5, 37., 11.5];
const SIZE: [u32; 2] = [1280, 800];
const PIXELS: w::Extent3d = w::Extent3d {
    width: 1280,
    height: 800,
    depth_or_array_layers: 1,
};

pub(super) fn shade(rgba: &[u8]) -> f64 {
    let mut sum = 0.;
    for y in (360..720).step_by(4) {
        for x in (160..880).step_by(4) {
            let i = 4 * (y * 1280 + x);
            let [r, g, b] = [0, 1, 2].map(|c| f64::from(rgba[i + c]));
            sum += 0.2126 * r + 0.7152 * g + 0.0722 * b;
        }
    }
    sum / (180. * 90.)
}

fn verify(values: &[f64], hold: f64) -> Result<()> {
    ensure!(values.len() == 61 && hold.is_finite());
    let mut prev = values[0];
    for &v in values {
        ensure!(
            v >= hold - 3. && v <= values[0] + 3. && (v - prev).abs() < 12.,
            "Brightness excursion: {prev} to {v} with stable {hold}"
        );
        prev = v;
    }
    ensure!((prev - hold).abs() < 3.);
    Ok(())
}

#[test]
fn forest_excludes_the_hotbar_and_rejects_flashes() {
    let mut rgb = vec![0; 1280 * 800 * 4];
    for y in 360..720 {
        for x in 160..880 {
            rgb[(y * 1280 + x) * 4 + 1] = 255;
        }
    }
    assert!((shade(&rgb) - 182.376).abs() < 0.001);
    let mut curve: Vec<_> = (0..61).map(|i| 120. - f64::from(i)).collect();
    verify(&curve, 60.).unwrap();
    curve[34] += 11.;
    assert!(verify(&curve, 60.).is_err());
    curve[34] = f64::NAN;
    assert!(verify(&curve, 60.).is_err());
    curve[34] = 86.;
    curve[59] = 56.9;
    assert!(verify(&curve, 60.).is_err());
    assert!(verify(&curve[..60], 60.).is_err());
}

struct Forest<'a> {
    t: &'a mut Trial,
    start: &'a Startup,
    opts: Settings,
    driver: Driver,
    previous: Instant,
    color: w::TextureView,
    depth: w::TextureView,
    actors: Actors,
}

pub(super) fn target(r: &Renderer, format: w::TextureFormat) -> w::TextureView {
    r.device
        .create_texture(&w::TextureDescriptor {
            label: Some("forest light meter"),
            size: PIXELS,
            mip_level_count: 1,
            sample_count: 1,
            dimension: w::TextureDimension::D2,
            format,
            usage: w::TextureUsages::RENDER_ATTACHMENT
                | w::TextureUsages::COPY_SRC
                | w::TextureUsages::TEXTURE_BINDING,
            view_formats: &[],
            texture_binding_view_dimension: None,
        })
        .create_view(&Default::default())
}

impl Forest<'_> {
    fn quality(&mut self, preset: Preset) -> Result<()> {
        if preset == Preset::Custom {
            self.opts.customize(Quality {
                gi: false,
                ..self.opts.quality()
            });
        } else {
            self.opts.select(preset);
        }
        let q = self.opts.quality();
        let r = &mut self.t.renderer;
        r.set_indirect(q.gi)?;
        r.set_shadows(Some(q.shadow))?;
        let low = q.shadow == Shadow::Low;
        r.set_msaa(if low { 1 } else { 4 }, SIZE)?;
        r.set_fxaa(low.then_some(SIZE))?;
        Ok(())
    }

    fn sample(&mut self, name: &str, number: u32, expected: u32, save: bool) -> Result<f64> {
        let t = &mut self.t;
        let mut camera = t.game.camera().context("Missing forest camera")?;
        camera.view = View {
            yaw: 0.,
            pitch: -0.24,
        };
        let world = t.game.frame().world;
        let (feet, height) = if name == "rejoin" {
            ensure!(world.body.grounded && !world.flying);
            ([-191.5, 36.002, 11.5], 37.582)
        } else {
            ensure!(world.flying);
            (SITE, 38.58)
        };
        ensure!(
            at(world.body.position, feet) && at(camera.eye, [-191.5, height, 11.5]),
            "Unexpected camera {camera:?}"
        );
        let now = Instant::now();
        let delta = now.duration_since(self.previous).as_secs_f32();
        self.previous = now;
        let r = &mut t.renderer;
        let ready = r.indirect_ready(&t.game);
        ensure!(ready == (expected > 0));
        let weather = self
            .driver
            .present(
                &t.game,
                Options {
                    features: &self.start.features,
                    settings: &self.opts,
                    focused: true,
                    menu_visible: false,
                    gi_ready: ready,
                },
                delta,
                None,
            )
            .context("No calendar")?;
        let seconds = t.start.elapsed().as_secs_f64();
        r.set_weather(Some(&weather));
        r.set_water_surface(Some(&self.depth), seconds)?;
        let rgba = t.reader.read(1280 * 800 * 4, |enc, buffer| {
            let (draws, _, _) = r.encode_world(
                enc,
                &self.color,
                &self.depth,
                WorldView {
                    camera,
                    seconds,
                    size: SIZE,
                    equipment: false,
                    actors: &self.actors,
                },
            )?;
            let s = draws.indirect;
            ensure!(
                s.frame == expected && s.active == ready && (s.blend == 1.) == (expected > 36),
                "{name} {number} {s:?}"
            );
            ensure!(draws.photo == draws.solid && draws.photo > 0);
            if ready {
                let g = draws.vegetation;
                ensure!(g.pending == 0 && !g.capped && g.calls > 0);
                if name == "rejoin" {
                    let eye = glam::Vec3::from(camera.eye).round();
                    let count = r
                        .terrain()
                        .anchor_sources()
                        .flat_map(|(_, _, groups)| groups.iter().map(|(_, points)| points))
                        .map(|points| {
                            points
                                .iter()
                                .filter(|&&p| {
                                    glam::Vec3::from(p).distance_squared(eye) <= 47. * 47.
                                })
                                .take(256)
                                .count()
                        })
                        .sum::<usize>();
                    eprintln!("Landed: {count} anchors at {eye:?}, {g:?}");
                    ensure!(count == g.instances && count > 0);
                } else {
                    ensure!(g.instances == 6786);
                }
            }
            enc.copy_texture_to_buffer(
                self.color.texture().as_image_copy(),
                w::TexelCopyBufferInfo {
                    buffer,
                    layout: w::TexelCopyBufferLayout {
                        offset: 0,
                        bytes_per_row: Some(5120),
                        rows_per_image: Some(800),
                    },
                },
                PIXELS,
            );
            Ok(())
        })?;
        let value = shade(&rgba);
        writeln!(
            t.images,
            "{name} {number} {:.5} {:.3} {:.3} {value:.6}",
            seconds, weather.weather.seconds, weather.sky.daylight
        )?;
        if save {
            let file = File::create_new(t.out.join(format!("{name}-{number:02}.png")))?;
            let mut png = png::Encoder::new(file, 1280, 800);
            png.set_color(png::ColorType::Rgba);
            png.set_depth(png::BitDepth::Eight);
            png.set_source_srgb(png::SrgbRenderingIntent::Perceptual);
            let mut writer = png.write_header()?;
            writer.write_image_data(&rgba)?;
            writer.finish()?;
            eprintln!("{name} frame={number} shade={value:.3}");
        }
        Ok(value)
    }

    fn curve(&mut self, name: &str, slow: bool) -> Result<Vec<f64>> {
        let mut values = Vec::new();
        for i in 0..=60 {
            let start = Instant::now();
            self.t.step(name, 0.)?;
            values.push(self.sample(name, i, i + 1, matches!(i, 0 | 1 | 3 | 12 | 24 | 36 | 60))?);
            if slow {
                thread::sleep(Duration::from_millis(50).saturating_sub(start.elapsed()));
            }
        }
        Ok(values)
    }

    fn route(&mut self) -> Result<()> {
        self.quality(Preset::High)?;
        self.t.login()?;
        self.t.command("/fly on")?;
        self.t.wait("flight", 15, |g, _| g.frame().world.flying)?;
        thread::sleep(Duration::from_millis(620));
        self.t.command("/tp -191.5 37 11.5")?;
        let start = Instant::now();
        let mut last = None;
        loop {
            ensure!(start.elapsed() < Duration::from_secs(60));
            let report = self.t.step("load", 0.)?;
            let f = self.t.game.frame();
            if at(f.world.body.position, SITE) {
                if self.t.renderer.indirect_ready(&self.t.game) {
                    break;
                }
                if report.is_some_and(|r| r.near_current >= 390)
                    && f.world.terrain.blocks.len() == 392
                {
                    last = Some(self.sample("loading", self.t.index as u32, 0, true)?);
                }
            }
            thread::sleep(Duration::from_millis(5));
        }
        let last = last.context("Missing pre-activation sample")?;
        let mut camera = self.t.game.camera().unwrap();
        camera.view = View {
            yaw: 0.,
            pitch: -0.24,
        };
        probe::settle(&mut self.t.renderer, camera, &mut self.t.images)?;
        let mesh = self.t.renderer.update(&mut self.t.game)?;
        let occupied = mesh
            .near_sections()
            .filter(|section| section.vertices > 0)
            .count();
        eprintln!("Nonempty forest sections={occupied}");
        ensure!(mesh.destination_ready() && occupied == 143);
        let arrival = self.curve("arrival", false)?;
        let old = self.t.game.frame().scope;
        let _ = self.t.game.focus(false);
        ensure!(old != self.t.game.frame().scope && self.t.renderer.indirect_ready(&self.t.game));
        self.t.step("blur", 0.)?;
        self.sample("blur", 0, 62, true)?;
        let _ = self.t.game.focus(true);
        self.t.step("hold", 0.)?;
        let hold = self.sample("hold", 0, 63, true)?;
        self.quality(Preset::Custom)?;
        self.t.step("direct", 0.)?;
        let direct = self.sample("direct", 0, 0, true)?;
        self.quality(Preset::High)?;
        let restored = self.curve("restored", false)?;
        self.quality(Preset::Low)?;
        self.t.step("low", 0.)?;
        self.sample("low", 0, 0, true)?;
        self.quality(Preset::High)?;
        let high = self.curve("high", false)?;
        self.quality(Preset::Custom)?;
        self.t.step("off", 0.)?;
        self.sample("off", 0, 0, true)?;
        self.quality(Preset::High)?;
        let slow = self.curve("slow", true)?;
        for values in [&arrival, &restored, &high, &slow] {
            verify(values, hold)?;
        }
        ensure!((last - arrival[0]).abs() < 12. && (direct - hold).abs() > 10.);
        let source = self.t.game.frame().frontier_source.context("No source")?;
        self.t.stop(false)?;
        ensure!(!self.t.renderer.indirect_ready(&self.t.game));
        let _ = self.t.game.start(self.start, settings::Mode::Sandbox)?;
        self.t.wait("rejoin", 60, |g, r| {
            guard(r) && g.frame().frontier_source.is_some_and(|n| n != source)
        })?;
        ensure!(self.t.renderer.indirect_ready(&self.t.game));
        probe::settle(&mut self.t.renderer, camera, &mut self.t.images)?;
        ensure!(self.t.renderer.foliage.residency().instances == 6786);
        // Landing shifts the rounded 47 m sphere down by one cell.
        let landed = self.t.game.camera().context("Missing landing camera")?;
        probe::settle(&mut self.t.renderer, landed, &mut self.t.images)?;
        self.sample("rejoin", 0, 1, true)?;
        Ok(())
    }
}

#[test]
#[ignore = "Requires a private sandbox, EXA_M10X_DIR and exclusive Vulkan"]
fn forest_transition() -> Result<()> {
    sandbox("EXA_M10X_DIR", |t, start| {
        let color = target(&t.renderer, probe::COLOR);
        let depth = target(&t.renderer, DEPTH);
        Forest {
            t,
            start,
            color,
            depth,
            opts: Settings::default(),
            driver: Driver::default(),
            previous: Instant::now(),
            actors: Actors::new(true, true),
        }
        .route()
    })
}
