//! Cancel the lighting transition while moving, after enabling and at disconnect.
use super::*;
use crate::{
    actors::Actors,
    gpu::{water::Surface, WorldView, DEPTH},
};
use exa_native_client::{
    settings::{Preset, Quality, Settings},
    weather::{Driver, Options},
};
use wgpu as w;

struct Monitor {
    settings: Settings,
    weather: Driver,
    actors: Actors,
    color: w::TextureView,
    depth: w::TextureView,
}

impl Monitor {
    fn change(&mut self, t: &mut Trial, enabled: bool) -> Result<()> {
        self.settings.customize(Quality {
            gi: enabled,
            ..self.settings.quality()
        });
        t.game.apply_settings(&self.settings);
        t.renderer.set_indirect(enabled)?;
        ensure!(t.renderer.indirect.is_some() == enabled);
        Ok(())
    }

    fn draw(&mut self, t: &mut Trial, start: &Startup, age: u32) -> Result<()> {
        let settings = &self.settings;
        let enabled = settings.quality().gi;
        let r = &mut t.renderer;
        let ready = r.indirect_ready(&t.game);
        ensure!(ready == (age != 0) && enabled == r.indirect.is_some());
        let optics = self.weather.present(
            &t.game,
            Options {
                settings,
                features: &start.features,
                focused: true,
                menu_visible: false,
                gi_ready: ready,
            },
            1. / 60.,
            None,
        );
        ensure!(optics.is_some() == start.features.v7);
        if let Some(projection) = &optics {
            let a = projection
                .atmosphere
                .context("Missing local illumination")?;
            ensure!(a.fog_length == 38. && (ready || a.bounce_energy == [0.; 2]));
        }
        r.set_weather(optics.as_ref());
        ensure!((r.lighting.water[2] >= 0.) == start.features.v7);
        let camera = t.game.camera().context("Missing survey camera")?;
        let seconds = t.start.elapsed().as_secs_f64();
        r.set_water_surface(Some(&self.depth), seconds)?;
        let mut enc = r.device.create_command_encoder(&Default::default());
        let (scene, _, _) = r.encode_world(
            &mut enc,
            &self.color,
            &self.depth,
            WorldView {
                camera,
                seconds,
                size: [1280, 800],
                actors: &self.actors,
                equipment: false,
            },
        )?;
        let submission_index = r.queue.submit([enc.finish()]);
        ensure!(submission_index.is_some());
        r.device.poll(w::PollType::Wait {
            submission_index,
            timeout: Some(Duration::from_secs(10)),
        })?;
        r.faults.check()?;
        let gi = scene.indirect;
        ensure!(
            gi.active == ready && gi.frame == age && gi.blend == 0.,
            "Unexpected history {gi:?}"
        );
        ensure!(scene.solid > 0 && scene.photo == scene.solid && scene.shadows.layers == 4);
        writeln!(
            t.images,
            "frame={} v7={} enabled={enabled} {gi:?}",
            t.index, start.features.v7
        )?;
        Ok(())
    }

    fn route(&mut self, t: &mut Trial, start: &Startup) -> Result<()> {
        self.settings.select(Preset::High);
        t.renderer
            .set_shadows(Some(self.settings.quality().shadow))?;
        t.renderer.set_msaa(4, [1280, 800])?;
        self.change(t, true)?;
        t.login()?;
        t.command("/fly on")?;
        t.wait("flight", 20, |g, r| g.frame().world.flying && guard(r))?;
        self.draw(t, start, 1)?;
        let source = t
            .game
            .frame()
            .frontier_source
            .context("Missing first source")?;

        t.teleport("jump", FOREST, true)?;
        ensure!(
            !t.renderer.indirect_ready(&t.game),
            "Reused the old destination"
        );
        self.change(t, false)?;
        self.change(t, true)?;
        let cut = t.renderer.update(&mut t.game)?;
        ensure!(!cut.destination_ready() && !t.renderer.indirect_ready(&t.game));
        self.change(t, false)?;
        t.wait("remain-off", 60, |_, r| guard(r))?;
        self.draw(t, start, 0)?;

        for v7 in [true, false] {
            let mut setup = start.clone();
            setup.features.v7 = v7;
            setup.features.v9 = v7;
            self.change(t, true)?;
            t.step("start-fill", 0.)?;
            self.draw(t, &setup, 1)?;
            self.change(t, false)?;
            for _ in 0..40 {
                t.step("canceled", 0.)?;
                self.draw(t, &setup, 0)?;
            }
        }

        self.change(t, true)?;
        t.step("restart", 0.)?;
        self.draw(t, start, 1)?;
        thread::sleep(Duration::from_millis(620));
        t.command("/tp -191.5 69 0.5")?;
        t.wait("vertical", 10, |g, _| {
            at(g.frame().world.body.position, [-191.5, 69., 0.5])
        })?;
        ensure!(t.renderer.indirect_ready(&t.game));
        self.draw(t, start, 1)?;
        ensure!(matches!(&t.renderer.water, Surface::Optical(view,_) if view == &self.depth));
        t.stop(false)?;
        ensure!(!t.renderer.indirect_ready(&t.game));
        ensure!(
            !matches!(t.renderer.water, Surface::Optical(..)),
            "Disconnected world retained the water depth binding"
        );
        let weather = self.weather.present(
            &t.game,
            Options {
                settings: &self.settings,
                features: &start.features,
                focused: true,
                menu_visible: true,
                gi_ready: false,
            },
            1. / 60.,
            None,
        );
        ensure!(weather.is_none());
        t.renderer.set_weather(weather.as_ref());
        ensure!(t.renderer.lighting.water[2] < 0.);
        let _ = t.game.start(start, settings::Mode::Sandbox)?;
        t.wait("new-source", 60, |g, r| {
            guard(r) && g.frame().frontier_source.is_some_and(|next| next != source)
        })?;
        let previous = std::mem::replace(&mut self.depth, diffuse::target(&t.renderer, DEPTH));
        self.draw(t, start, 1)?;
        ensure!(t.renderer.water.binding(&previous).is_err());
        ensure!(t.renderer.water.binding(&self.depth)?.is_some());
        eprintln!("Lighting cancellation and depth replacement verified");
        Ok(())
    }
}

#[test]
#[ignore = "Requires guarded Vulkan, a fresh EXA_M11O_DIR and an isolated sandbox"]
fn cancel_indirect_in_flight() -> Result<()> {
    sandbox("EXA_M11O_DIR", |t, start| {
        let mut monitor = Monitor {
            settings: Settings::default(),
            weather: Driver::default(),
            actors: Actors::new(true, true),
            color: diffuse::target(&t.renderer, probe::COLOR),
            depth: diffuse::target(&t.renderer, DEPTH),
        };
        monitor.route(t, start)
    })
}
