//! Fixed presentation times over an unmodified single-player session.
use super::*;
use crate::gpu::Horizon;
use exa_native_client::{
    input::View,
    settings::Settings,
    weather::{Driver, Options, Replay},
};

mod sound;

const SIZE: [u32; 2] = [1280, 800];
const PLANE: usize = 1280 * 800 * 4;

fn look(eye: [f32; 3], target: [f32; 3]) -> Camera {
    let [x, y, z] = std::array::from_fn(|i| target[i] - eye[i]);
    camera(eye, x.atan2(-z), y.atan2(x.hypot(z)))
}

fn camera(eye: [f32; 3], yaw: f32, pitch: f32) -> Camera {
    Camera {
        eye,
        view: View { yaw, pitch },
        fov_degrees: 72.,
    }
}

fn river_brightness(image: &[u8]) -> f32 {
    let mut total = 0.;
    let mut n = 0;
    for y in (435..575).step_by(4) {
        for x in (375..700).step_by(4) {
            let i = (y * 1280 + x) * 4;
            let [r, g, b] = [0, 1, 2].map(|j| f32::from(image[i + j]));
            total += 0.2126 * r + 0.7152 * g + 0.0722 * b;
            n += 1;
        }
    }
    total / n as f32
}

#[test]
fn river_sampling_uses_the_reference_rectangle_and_srgb_coefficients() {
    let mut plane = vec![0; PLANE];
    for y in 435..575 {
        for x in 375..700 {
            plane[(1280 * y + x) * 4 + 1] = 255;
        }
    }
    assert!((river_brightness(&plane) - 182.376).abs() < 0.01);
}

struct Scene<'a> {
    trial: &'a mut Trial,
    driver: Replay,
    opts: Options<'a>,
}

impl Scene<'_> {
    fn arrive(&mut self, phase: &str, position: [f32; 3]) -> Result<()> {
        self.trial.teleport(phase, position, false)?;
        let world = self.trial.game.frame().world;
        ensure!(world.terrain.blocks.len() == 392 && world.flying);
        Ok(())
    }

    fn shot(&mut self, name: &str, cam: Camera, seconds: u64) -> Result<Vec<u8>> {
        self.phase(name, cam, seconds, 7.)
    }

    fn phase(&mut self, name: &str, cam: Camera, seconds: u64, wave: f64) -> Result<Vec<u8>> {
        let t = &mut self.trial;
        let before = t.game.frame().world.calendar;
        let frame = self.driver.present(
            &t.game,
            cam,
            Duration::from_secs(seconds),
            self.opts,
            0.25,
            None,
        );
        ensure!(self.opts.features.v7 == frame.is_some());
        if let Some(p) = &frame {
            let w = p.weather;
            ensure!(w.seconds == seconds as f64 && p.surface.heights.iter().all(|h| *h >= 0));
            writeln!(
                t.images,
                "{name} exposure={} weather={w:?} river={} cold={} trees={} sky={:?}",
                p.exposure, p.surface.water, p.surface.cold, p.surface.forest, p.atmosphere
            )?;
            match name {
                "rain" => ensure!(w.rain > 0. && p.exposure == 1. && p.surface.water > 0.),
                "drying" => ensure!(w.rain == 0. && w.wetness > 0.),
                "grove" => ensure!(p.surface.forest > 0. && w.rain > 0.),
                "snow" => ensure!(w.snow > 0. && w.rain == 0.),
                "cave" => ensure!(p.exposure == 0.),
                _ => (),
            }
        }
        let mut frame = frame;
        if name.ends_with("-still") {
            let p = frame.as_mut().context("Missing precipitation sample")?;
            ensure!(p.particles != [0; 3]);
            p.particles = [0; 3];
        }
        let particles = frame.as_ref().map_or([0; 3], |p| p.particles);
        let r = &mut t.renderer;
        r.set_horizon(if self.opts.features.v9 {
            Horizon::Layered
        } else {
            Horizon::Standard
        });
        r.set_weather(frame.as_ref());
        let shot = t.reader.capture(&t.out, name, SIZE, |enc, color, depth| {
            r.set_water_surface(Some(depth), wave)?;
            let draws = r.encode(enc, color, depth, cam, SIZE)?;
            ensure!(draws.solid > 0 && draws.photo == draws.solid);
            ensure!(draws.precipitation == particles);
            if name == "morning" {
                ensure!(draws.water > 0);
            }
            writeln!(
                t.images,
                "{name} solid={} water={} precipitation={particles:?}",
                draws.solid, draws.water
            )?;
            Ok(())
        })?;
        ensure!(before == t.game.frame().world.calendar);
        writeln!(t.images, "{name} patch={}", river_brightness(&shot))?;
        Ok(shot)
    }

    fn rainfall(&mut self, name: &str, cam: Camera) -> Result<Vec<u8>> {
        let weather = self.shot(name, cam, 41760)?;
        let still = self.shot(&format!("{name}-still"), cam, 41760)?;
        ensure!(weather[PLANE..] == still[PLANE..]);
        let changed = weather[..PLANE]
            .as_chunks::<4>()
            .0
            .iter()
            .zip(still[..PLANE].as_chunks::<4>().0)
            .filter(|(a, b)| a != b)
            .count();
        writeln!(self.trial.images, "{name} precipitation_pixels={changed}")?;
        if name == "cave" {
            ensure!(changed == 0, "Shelter leaked");
        } else {
            ensure!(changed > 0, "No visible drops in {name}");
        }
        Ok(weather)
    }

    fn river(&mut self, cam: Camera) -> Result<(f32, f32)> {
        let first = self.shot("morning", cam, 28800)?;
        let mut night = 0.;
        for (name, seconds) in [
            ("noon", 43200),
            ("sunset", 63900),
            ("night", 82800),
            ("dawn", 21600),
            ("rain", 41760),
            ("drying", 47160),
        ] {
            let shot = if name == "rain" {
                self.rainfall(name, cam)?
            } else {
                self.shot(name, cam, seconds)?
            };
            ensure!(first[PLANE..] == shot[PLANE..] && first[..PLANE] != shot[..PLANE]);
            if name == "night" {
                night = river_brightness(&shot);
            }
        }
        let day = river_brightness(&first);
        for wave in [0., 0.75, 2.25] {
            let mut light = [0.; 2];
            for (i, seconds) in [28800, 82800].into_iter().enumerate() {
                let name = format!("phase-{seconds}-{wave}");
                let shot = self.phase(&name, cam, seconds, wave)?;
                ensure!(first[PLANE..] == shot[PLANE..]);
                light[i] = river_brightness(&shot);
            }
            ensure!(
                light[0] > 100. && light[0] < 175. && (light[0] - day).abs() < 10.,
                "Day phase {wave} {light:?}"
            );
            ensure!(
                light[1] > 30. && light[1] < 0.75 * light[0] && (light[1] - night).abs() < 10.,
                "Night phase {wave} {light:?}"
            );
        }
        let original = self.opts.features;
        let mut off = original.clone();
        off.v7 = false;
        off.v9 = false;
        let mut fallback = Scene {
            trial: self.trial,
            driver: Replay::default(),
            opts: Options {
                features: &off,
                ..self.opts
            },
        };
        let day = fallback.shot("static-morning", cam, 28800)?;
        let dark = fallback.shot("static-night", cam, 82800)?;
        ensure!(day == dark && day[PLANE..] == first[PLANE..]);
        self.shot("vista", look([-63., 39., 158.], [-49., 25., 100.]), 28800)?;
        Ok((river_brightness(&first), night))
    }
}

#[test]
#[ignore = "requires exclusive Vulkan and private local TLS sandbox"]
fn river_and_shelter() -> Result<()> {
    sandbox("EXA_M10H_DIR", |trial, start| {
        trial.login()?;
        trial.wait("sync", 30, |g, _| {
            g.frame()
                .world
                .calendar
                .is_some_and(|(_, c)| c.elapsed_seconds() >= 1)
        })?;
        let opts = Options {
            features: &start.features,
            settings: &Settings::default(),
            focused: true,
            menu_visible: false,
            gi_ready: false,
        };
        let mut live = Driver::default();
        let seconds = live
            .present(&trial.game, opts, 0., None)
            .context("No clock")?
            .weather
            .seconds;
        ensure!(
            seconds
                == 28800.
                    + trial
                        .game
                        .frame()
                        .world
                        .calendar
                        .unwrap()
                        .1
                        .elapsed_seconds() as f64
        );
        trial.command("/fly on")?;
        trial.wait("flight", 10, |g, _| g.frame().world.flying)?;
        let mut scene = Scene {
            trial,
            driver: Replay::default(),
            opts,
        };
        scene.arrive("river", [-63.5, 29., 151.5])?;
        let river = look([-69., 27., 155.], [-61., 25., 144.]);
        let (day, night) = scene.river(river)?;
        eprintln!("Synchronized {seconds} river day={day} night={night}");
        sound::river_mix(scene.trial, river, opts)?;
        scene.arrive("grove", FOREST)?;
        scene.rainfall("grove", camera([-191.5, 38.6, 11.5], 0., -0.24))?;
        scene.arrive("ice", [192.5, 91., 0.5])?;
        scene.rainfall("snow", camera([192.5, 77., 0.5], 0.4, -0.36))?;
        scene.arrive("underground", [328.5, 14., 327.5])?;
        scene.rainfall("cave", camera([328.5, 15.58, 327.5], 0., 0.))?;
        ensure!(day > 100. && day < 175., "River day {day}");
        ensure!(night > 30. && night < 0.75 * day, "River night {night}");
        Ok(())
    })
}
