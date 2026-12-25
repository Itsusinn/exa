use super::*;
use crate::{
    audio::Cue,
    input::Mode,
    settings::{Preset, Startup},
};
use exa_protocol::{ServerMessage, AIR, SNOW, STONE, WORLD_HEIGHT};
use std::{
    path::{Path, PathBuf},
    time::{SystemTime, UNIX_EPOCH},
};

mod online;

fn start(arg: &str) -> (Startup, PathBuf) {
    let base = std::env::var_os("EXA_HOST_TEST_DIR").map_or_else(
        || Path::new(env!("CARGO_MANIFEST_DIR")).join("../../target/native-weather"),
        PathBuf::from,
    );
    let stamp = SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .unwrap()
        .as_nanos();
    let dir = base.join(format!("weather-{}-{stamp}", std::process::id()));
    let start = Startup::resolve([arg], &dir, Some(&dir), |key| {
        (key == "EXA_SAVE_PATH").then(|| dir.join("world.bin").into_os_string())
    })
    .unwrap();
    (start, dir)
}

fn options<'a>(start: &'a Startup, settings: &'a Settings) -> Options<'a> {
    Options {
        features: &start.features,
        settings,
        focused: true,
        menu_visible: false,
        gi_ready: true,
    }
}

fn mixer() -> Mixer {
    let root = Path::new(env!("CARGO_MANIFEST_DIR")).join("../../assets/audio");
    Mixer::load(root, 48000, 17).unwrap()
}

fn audible(mixer: &mut Mixer) -> bool {
    let mut pcm = [[0.; 2]; 1024];
    mixer.mix(&mut pcm);
    pcm.iter().flatten().any(|v| v.abs() > 0.)
}

#[test]
fn front_and_midnight_follow_the_original_clock() {
    let mut clock = Clock::default();
    assert_eq!(clock.seconds(None, 99.), START);
    assert_eq!(clock.seconds(Some(57600), 0.1), 86400.);
    assert_eq!(clock.seconds(Some(57600), 0.25), 86400.25);
    assert_eq!(clock.seconds(Some(57600), 90.), 86401.);
    assert_eq!(clock.seconds(Some(57601), 0.1), 86401.);
    assert_eq!(clock.seconds(None, 0.1), START);
    let clear = Weather::at(START, 0.);
    assert_eq!((clear.cloud, clear.wetness, clear.wind), (0., 0., 0.13));
    let rain = Weather::at(41760., 0.17999);
    let snow = Weather::at(41760., 0.18);
    assert!(rain.rain > 0.55 && rain.cloud == 1.);
    assert_eq!((rain.rain, rain.snow), (snow.snow, snow.rain));
    let tail = Weather::at(47160., 0.);
    assert!(tail.rain == 0. && tail.wetness > 0. && tail.wetness < rain.wetness);
    assert_eq!(Weather::at(START + PERIOD, 0.).wetness, 0.);
    assert_ne!(Weather::at(41760. + PERIOD, 0.).rain, rain.rain);
    assert_eq!(Weather::at(41760., 0.), rain);
}

#[test]
fn light_direction_twilight_and_cloud_cooldown() {
    let mut cycle = sky::Cycle::default();
    let clear = Weather::at(START, 0.);
    let morning = cycle.update(clear, 0.);
    assert_eq!(morning, Sky::default());
    assert!((morning.solar[1] - 38_f32.to_radians().sin()).abs() < 1e-6);
    assert!(morning.solar[0] < 0. && morning.solar[2] > 0.);
    assert_eq!(morning.energy, 1.02);
    assert_eq!(morning.color, [1., 240. / 255., 218. / 255.]);
    let rain = Weather { rain: 1., ..clear };
    assert_eq!(cycle.update(rain, 0.3), morning);
    assert!(cycle.update(rain, 1.).energy < 0.3);
    let calm = Weather {
        seconds: 39600.,
        wind: 0.,
        ..clear
    };
    let sun = cycle.update(calm, 0.);
    let storm = cycle.update(
        Weather {
            cloud: 0.9,
            wind: 1.,
            ..calm
        },
        1.,
    );
    assert!((storm.storm - 0.81).abs() < 1e-6 && storm.energy < sun.energy * 0.5);
    assert!((storm.drift[0] - sun.drift[0]).abs() > 0.1);
    assert_eq!(storm.solar, sun.solar);
    let mut previous = None::<Sky>;
    for minute in 0..=1440 {
        let seconds = f64::from(minute * 60);
        let sky = cycle.update(Weather { seconds, ..clear }, 0.);
        assert!(sky.toward_light[1] >= 0.);
        assert_eq!(sky.solar.map(f32::abs), sky.toward_light.map(f32::abs));
        if let Some(last) = previous {
            assert!((sky.daylight - last.daylight).abs() < 0.025);
            assert!(sky
                .solar
                .iter()
                .zip(last.solar)
                .all(|(a, b)| (a - b).abs() < 0.01));
            assert!(sky
                .drift
                .iter()
                .zip(last.drift)
                .all(|(a, b)| (a - b).abs() < 0.1));
        }
        match minute {
            0 | 1440 => {
                assert!(sky.moon && sky.energy == 0.16 && sky.daylight == 0.);
                assert!(sky.color[2] > sky.color[0]);
            }
            360 | 1080 => assert!(sky.energy < 0.001 && sky.dusk > 0.999),
            720 => assert!(sky.energy > morning.energy && sky.daylight == 1.),
            _ => {}
        }
        previous = Some(sky);
    }
}

#[test]
fn signed_grid_edits_jumps_unload_and_distant_only() {
    use exa_protocol::{distant_tile_block_count, DistantTileKey};
    let (start, _) = start("--demo");
    let settings = Settings::default();
    let opts = options(&start, &settings);
    let mut m = Model::default();
    m.ready = true;
    m.body.position = [-0.1, 7., -2.2];
    let eye = [-0.1, 8.58, -2.2];
    let mut d = Driver::default();
    for y in (0..WORLD_HEIGHT).step_by(16) {
        m.apply(ServerMessage::Chunk3d {
            origin: [-16, y, -16],
            blocks: vec![AIR; 4096],
        });
    }
    m.terrain.set([-1, 11, -3], STONE);
    let p = d.project(&m, eye, opts, 41760., 0.01).unwrap();
    assert_eq!(p.surface.origin, [-17, -19]);
    assert_eq!((p.sample_revision, p.exposure), (1, 0.));
    assert!(p.particles[0] > 0 && p.particles[1] == 0 && p.particles[2] > 0);
    let open = p.atmosphere.unwrap().openness;
    assert!(open > 0. && open < 1.);
    let mut blocks = vec![AIR; 4096];
    blocks[6 * 256..7 * 256].fill(SNOW);
    m.apply(ServerMessage::Chunk3d {
        origin: [-16, 0, -16],
        blocks,
    });
    let p = d.project(&m, eye, opts, 41760., 0.01).unwrap();
    assert_eq!((p.sample_revision, p.exposure), (1, 0.));
    let p = d.project(&m, eye, opts, 41760., 0.13).unwrap();
    assert_eq!((p.sample_revision, p.exposure), (2, 1.));
    assert!(p.particles[0] == 0 && p.particles[1] > 0 && p.particles[2] == 0);
    assert!(p.atmosphere.unwrap().openness > open);
    let mut low = Settings::default();
    low.select(Preset::Low);
    let p = d
        .project(&m, eye, options(&start, &low), 41760., 0.)
        .unwrap();
    assert_eq!(p.particles[1], (1024. * p.weather.snow).ceil() as u32);
    let p = d.project(&m, eye, opts, 47160., 0.).unwrap();
    assert!(p.weather.wetness > 0. && p.particles == [0; 3]);
    assert_eq!(p.weather_time, 47160. % 64.);
    let edge = [0.1, eye[1], eye[2]];
    let p = d.project(&m, edge, opts, 41760., 0.01).unwrap();
    assert_eq!((p.sample_revision, p.exposure), (2, 0.));
    let p = d.project(&m, edge, opts, 41760., 0.13).unwrap();
    assert_eq!(p.surface.origin, [-16, -19]);
    m.body.position[1] += 4.;
    let p = d.project(&m, edge, opts, 41760., 0.01).unwrap();
    assert_eq!(p.sample_revision, 4);
    m.apply(ServerMessage::UnloadColumn { column: [-1, -1] });
    let p = d.project(&m, eye, opts, 41760., 0.13).unwrap();
    assert_eq!(p.surface.height(-1, -3), None);
    assert!(m.distant.view(1, [6, 0]));
    let key = DistantTileKey {
        origin: [96, 0],
        stride: 1,
    };
    let blocks = vec![AIR; distant_tile_block_count(key).unwrap()];
    assert!(m.distant.insert(1, key, 1, blocks));
    let p = d.project(&m, [100., 9., 1.], opts, 41760., 0.01).unwrap();
    assert_eq!((p.sample_revision, p.exposure), (6, 0.));
    assert_eq!(p.atmosphere.unwrap().openness, 0.);
}

#[test]
fn a_new_life_replaces_cached_terrain_and_death_keeps_ambience() {
    use exa_protocol::{CharacterLife, SurvivalSnapshot};
    let (start, _) = start("--demo");
    let (game, file) = Controller::open(&start, Mode::Virtual).unwrap();
    let opts = options(&start, &file.values);
    let mut session = exa_client::session::Session::default();
    session.load_demo();
    let mut d = Driver::default();
    let mut m = mixer();
    for (generation, dead, serial) in [(1, false, 1), (1, true, 1), (2, false, 2)] {
        session.model.survival = Some(Box::new(SurvivalSnapshot {
            life: CharacterLife {
                generation,
                died_at: dead.then(Default::default),
            },
            death_cause: None,
            craft: None,
            utility: None,
            needs: Default::default(),
            remains: vec![],
        }));
        let frame = Frame {
            world: &session.model,
            ..game.frame()
        };
        let p = d
            .present_frame(&frame, game.camera(), opts, 0.01, Some(&mut m))
            .unwrap();
        assert_eq!(p.sample_revision, serial);
        assert_eq!(m.spatial_counts(), (usize::from(!dead), 0));
        assert!(audible(&mut m));
    }
}

#[test]
fn replay_changes_neither_clock_nor_live_sample() {
    let (mut start, _) = start("--demo");
    let (game, file) = Controller::open(&start, Mode::Virtual).unwrap();
    let camera = game.camera().unwrap();
    let mut driver = Driver::default();
    let mut replay = Replay::default();
    let mut m = mixer();
    let time = std::time::Duration::from_secs(41760);
    let opts = options(&start, &file.values);
    let clock = game.frame().world.calendar;
    let live = driver.present(&game, opts, 0., None).unwrap();
    let before = (live.sample_revision, live.weather);
    let p = replay
        .present(&game, camera, time, opts, 0.25, Some(&mut m))
        .unwrap();
    assert_eq!(p.weather.seconds, 41760.);
    assert!(p.weather.rain > 0. && audible(&mut m));
    assert_eq!(game.frame().world.calendar, clock);
    let live = driver.present(&game, opts, 0., None).unwrap();
    assert_eq!((live.sample_revision, live.weather), before);
    start.features.v7 = false;
    let off = options(&start, &file.values);
    assert!(replay
        .present(&game, camera, time, off, 0., Some(&mut m))
        .is_none());
    assert!(!audible(&mut m));
}

#[test]
fn controller_demo_drives_one_surface_and_the_real_mixer() {
    let (mut start, _) = start("--demo");
    let (mut game, mut file) = Controller::open(&start, Mode::Virtual).unwrap();
    let _ = game.focus(true);
    let _ = game.tick(0.04);
    let mut d = Driver::default();
    let mut m = mixer();
    let mut opts = options(&start, &file.values);
    let p = d.present(&game, opts, 0.04, Some(&mut m)).unwrap();
    assert_eq!(p.weather.seconds, START);
    assert_eq!(p.surface.floor_id, "exa:grass");
    assert_eq!(p.surface.origin, [12, 16]);
    assert_eq!(p.exposure, 1.);
    assert_eq!(p.atmosphere.unwrap().fog_length, 38.);
    let serial = p.sample_revision;
    let surface = std::ptr::from_ref(p.surface);
    assert_eq!(m.spatial_counts(), (1, 0));
    assert!(audible(&mut m));
    opts.menu_visible = true;
    let p = d.present(&game, opts, 0.15, Some(&mut m)).unwrap();
    assert_eq!(p.weather.seconds, START);
    assert_eq!(surface, std::ptr::from_ref(p.surface));
    assert_eq!(p.sample_revision, serial);
    assert!(!m.cue(Cue::Hit, 100));
    assert!(audible(&mut m));
    opts.focused = false;
    d.present(&game, opts, 0.02, Some(&mut m));
    assert!(!audible(&mut m) && !m.cue(Cue::Click, 500));
    assert_eq!(m.spatial_counts(), (0, 0));
    file.values.world_muted = true;
    file.values.select(Preset::Low);
    let opts = options(&start, &file.values);
    let p = d.present(&game, opts, 0.02, Some(&mut m)).unwrap();
    assert_eq!(p.atmosphere.unwrap().bounce_energy, [0.; 2]);
    assert_eq!(p.atmosphere.unwrap().fog_length, 0.);
    assert!(!audible(&mut m));
    file.values.world_muted = false;
    start.features.v9 = false;
    start.features.water = false;
    let opts = options(&start, &file.values);
    let p = d.present(&game, opts, 0.02, Some(&mut m)).unwrap();
    assert!(p.atmosphere.is_none() && p.water_daylight.is_none());
    assert!(audible(&mut m));
    start.features.v7 = false;
    let opts = options(&start, &file.values);
    assert!(d.present(&game, opts, 0.02, Some(&mut m)).is_none());
    assert!(!audible(&mut m) && m.cue(Cue::Click, 900));
    let _ = game.disconnect();
    assert!(d.present(&game, opts, 0.02, Some(&mut m)).is_none());
    assert!(!audible(&mut m));
    start.features.v7 = true;
    let _ = game.start(&start, crate::settings::Mode::Demo).unwrap();
    let opts = options(&start, &file.values);
    let p = d.present(&game, opts, 0.02, None).unwrap();
    assert!(p.sample_revision > serial);
}
