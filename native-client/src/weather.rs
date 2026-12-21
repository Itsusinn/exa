//! 每帧在 Controller::tick 后读取一次。画面借用本帧地表，混音器只在调用期间读取实体。
mod sky;
#[cfg(test)]
mod tests;

use crate::{
    audio::{self, Mixer},
    controller::Camera,
    settings::{Features, Settings},
    Controller, Flow, Frame,
};
pub use exa_client::presentation::weather::{Surface, SIDE};
use exa_client::{presentation::weather::sample, session::Model};
pub use sky::{Atmosphere, Sky};
use std::f64::consts::TAU;

const START: f64 = 28800.;
const PERIOD: f64 = 21600.;

#[derive(Clone, Copy)]
pub struct Options<'a> {
    pub features: &'a Features,
    pub settings: &'a Settings,
    pub focused: bool,
    pub menu_visible: bool,
    /// 近区尚未就绪或暂时退回直射时为 false。
    pub gi_ready: bool,
}

#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Weather {
    pub seconds: f64,
    pub cloud: f32,
    pub wind: f32,
    pub rain: f32,
    pub snow: f32,
    pub wetness: f32,
}

fn smooth(low: f64, high: f64, value: f64) -> f32 {
    let t = ((value - low) / (high - low)).clamp(0., 1.);
    (t * t * (3. - 2. * t)) as f32
}

impl Weather {
    // 每轮由同步时间直接确定。中途加入也能看到停雨后的残湿。
    fn at(seconds: f64, cold: f64) -> Self {
        let elapsed = seconds - START;
        let cycle = (elapsed / PERIOD).floor() as i64;
        let phase = elapsed.rem_euclid(PERIOD) / PERIOD;
        let roll = ((cycle + 71347) * 48271).rem_euclid(65521) as f32 / 65521.;
        let pulse = |a, b, c, d| smooth(a, b, phase) * (1. - smooth(c, d, phase));
        let cloud = pulse(0.10, 0.48, 0.70, 0.97);
        let power = 0.55 + 0.45 * roll;
        let precipitation = power * pulse(0.49, 0.56, 0.65, 0.72);
        let snowy = cold >= 0.18;
        Self {
            seconds,
            cloud,
            wind: 0.13 + cloud * (0.28 + 0.30 * roll) + 0.07 * (elapsed * TAU / 900.).sin() as f32,
            rain: if snowy { 0. } else { precipitation },
            snow: if snowy { precipitation } else { 0. },
            wetness: power * pulse(0.49, 0.61, 0.72, 0.98),
        }
    }
}

pub struct Projection<'a> {
    pub surface: &'a Surface,
    pub sample_revision: u64,
    pub exposure: f32,
    pub weather: Weather,
    pub sky: Sky,
    pub atmosphere: Option<Atmosphere>,
    /// 雨、雪、溅水的实例数上限，已应用粒子密度。
    pub particles: [u32; 3],
    pub weather_time: f32,
    /// 关闭动态水面时为 None，直射回退时为 1。
    pub water_daylight: Option<f32>,
}

#[derive(Default)]
struct Clock {
    sync: Option<u64>,
    fraction: f64,
}

impl Clock {
    fn seconds(&mut self, elapsed: Option<u64>, dt: f32) -> f64 {
        if elapsed.is_none() || self.sync != elapsed {
            self.sync = elapsed;
            self.fraction = 0.;
        } else {
            self.fraction = (self.fraction + f64::from(dt)).min(1.);
        }
        START + elapsed.unwrap_or(0) as f64 + self.fraction
    }
}

#[derive(Clone, Copy, PartialEq, Eq)]
struct Identity {
    generation: u64,
    source: Option<u64>,
    player: u32,
    life: u32,
}

#[derive(Default)]
struct View {
    identity: Option<Identity>,
    clock: Clock,
    surface: Option<Box<Surface>>,
    feet: [i32; 3],
    revision: u64,
    age: f32,
    cycle: sky::Cycle,
    local: sky::LocalSky,
}

#[derive(Default)]
pub struct Driver {
    view: View,
    serial: u64,
}

impl Driver {
    /// 每个 Controller 配一个 Driver。断开、切换中及 V7 关闭时返回 None，
    /// 此时清空降水与湿润，恢复 Sky::default()。无设备也可传入软件混音器。
    pub fn present(
        &mut self,
        game: &Controller,
        options: Options<'_>,
        delta: f32,
        mixer: Option<&mut Mixer>,
    ) -> Option<Projection<'_>> {
        self.present_frame(&game.frame(), game.camera(), options, delta, mixer)
    }

    fn present_frame(
        &mut self,
        frame: &Frame<'_>,
        camera: Option<Camera>,
        options: Options<'_>,
        delta: f32,
        mut mixer: Option<&mut Mixer>,
    ) -> Option<Projection<'_>> {
        if let Some(m) = mixer.as_mut() {
            m.configure(
                options.focused,
                options.settings.world_gain(options.features),
                options.settings.ui_sound,
            );
        }
        let model = frame.world;
        let Some(camera) = camera.filter(|c| {
            frame.flow == Flow::World
                && model.ready
                && c.eye
                    .iter()
                    .chain(&model.body.position)
                    .all(|v| v.is_finite())
                && exa_protocol::valid_voxel([c.eye[0].floor() as i32, 0, c.eye[2].floor() as i32])
                && (frame.demo
                    || model.online().is_some_and(|s| {
                        !s.failed() && frame.frontier_source == Some(s.source().connection)
                    }))
        }) else {
            self.view = View::default();
            if let Some(m) = mixer {
                m.present(None, 0.);
            }
            return None;
        };
        let identity = Identity {
            generation: frame.generation,
            source: frame.frontier_source,
            player: model.player_id,
            life: model.survival.as_ref().map_or(0, |s| s.life.generation),
        };
        let elapsed = if frame.demo {
            None
        } else {
            model.calendar.map(|(_, clock)| clock.elapsed_seconds())
        };
        let correction = self
            .view
            .clock
            .sync
            .zip(elapsed)
            .is_some_and(|(old, new)| new < old || new - old > 1);
        let dt = if delta.is_finite() { delta.max(0.) } else { 0. };
        // Mixer::present 自行处理会话、玩家和生命变化。额外清除同身份下的不连续输入。
        let source_changed = self
            .view
            .identity
            .is_some_and(|old| old.source != identity.source);
        if correction || source_changed {
            if let Some(m) = mixer.as_mut() {
                m.reset();
            }
        }
        if self.view.identity != Some(identity) || correction {
            self.view = View {
                identity: Some(identity),
                ..View::default()
            };
        }
        let projection = if options.features.v7 {
            let seconds = self.view.clock.seconds(elapsed, dt);
            self.project(model, camera.eye, options, seconds, dt)
        } else {
            self.view.surface = None;
            self.view.cycle = sky::Cycle::default();
            self.view.local = sky::LocalSky::default();
            self.view.clock = Clock::default();
            None
        };
        if let Some(m) = mixer {
            mix_frame(
                m,
                identity,
                model,
                camera,
                options.menu_visible,
                projection.as_ref(),
                dt,
            );
        }
        projection
    }

    fn project(
        &mut self,
        model: &Model,
        eye: [f32; 3],
        options: Options<'_>,
        seconds: f64,
        dt: f32,
    ) -> Option<Projection<'_>> {
        let feet = [eye[0], model.body.position[1] - 0.05, eye[2]].map(|v| v.floor() as i32);
        let [x, y, z] = feet;
        let view = &mut self.view;
        view.age += dt;
        let jump = x.abs_diff(view.feet[0]) > 1
            || z.abs_diff(view.feet[2]) > 1
            || y.abs_diff(view.feet[1]) > 3;
        if view.surface.is_none()
            || jump
            || (view.age >= 0.125 && (feet != view.feet || view.revision != model.revision))
        {
            view.surface = sample(model, feet).map(Box::new);
            view.revision = model.revision;
            view.feet = feet;
            view.age = 0.;
            self.serial = self.serial.wrapping_add(1);
        }
        let surface = view.surface.as_deref()?;
        let exposed = surface.height(x, z).is_some_and(|h| eye[1] >= h as f32);
        let weather = Weather::at(seconds, surface.cold);
        let sky = view.cycle.update(weather, dt);
        let quality = options.settings.quality();
        let gi = options.gi_ready && quality.gi;
        let atmosphere = if options.features.v9 {
            Some(view.local.update(surface, eye, sky, gi, quality.shadow, dt))
        } else {
            view.local = sky::LocalSky::default();
            None
        };
        let density = quality.particles.density();
        let particles = [
            8192. * weather.rain,
            4096. * weather.snow,
            768. * weather.rain,
        ]
        .map(|n| (n * density).ceil() as u32);
        Some(Projection {
            surface,
            sample_revision: self.serial,
            exposure: if exposed { 1. } else { 0. },
            weather,
            sky,
            atmosphere,
            particles,
            weather_time: seconds.rem_euclid(64.) as f32,
            water_daylight: options
                .features
                .water
                .then_some(if gi { sky.daylight } else { 1. }),
        })
    }
}

fn mix_frame(
    mixer: &mut Mixer,
    id: Identity,
    model: &Model,
    camera: Camera,
    menu_visible: bool,
    projection: Option<&Projection<'_>>,
    dt: f32,
) {
    let online = model.online();
    let scene = online.and_then(|s| s.scene());
    let row = |i: usize| {
        let a = &model.actors[i];
        if a.id == id.player || scene.is_some_and(|s| s.driven_by(a.id).is_some()) {
            return audio::Actor::default();
        }
        audio::Actor {
            id: a.id,
            kind: a.kind,
            hp: a.hp,
            position: a.position,
        }
    };
    let weather = projection.map_or_else(audio::Weather::default, |p| audio::Weather {
        seconds: p.weather.seconds,
        exposure: p.exposure,
        wind: p.weather.wind,
        forest: p.surface.forest as f32,
        water: p.surface.water as f32,
        rain: p.weather.rain,
        snow: p.weather.snow,
    });
    mixer.present(
        Some(audio::World {
            generation: id.generation,
            life_generation: id.life,
            player_id: id.player,
            menu_visible,
            dead: model.dead(),
            body: model.body.position,
            grounded: model.body.grounded,
            flying: model.flying,
            floor_id: projection.map_or("", |p| p.surface.floor_id.as_str()),
            weather,
            spatial: Some(audio::Spatial {
                ear: camera.eye,
                yaw: camera.view.yaw,
                // 漫游只有静态实体。联机按已发布的世界帧翻页，与地形修订无关。
                revision: online.and_then(|s| s.tick()).unwrap_or(0),
                len: model.actors.len(),
                row: &row,
            }),
        }),
        dt,
    );
}
