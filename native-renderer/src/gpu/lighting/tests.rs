use super::*;
use crate::gpu::{probe, Camera, Controller};
use crate::materials::Maps;
use anyhow::{ensure, Context, Result};
use exa_native_client::{
    input::{Mode, View},
    settings::{self, Startup},
    weather::Weather,
};
use std::time::{Duration, Instant};

fn sample(hour: f64, cloud: f32) -> Sky {
    Sky::from(Weather {
        seconds: hour * 3600.,
        cloud,
        wind: 0.3,
        rain: cloud * 0.75,
        snow: 0.,
        wetness: cloud,
    })
}

#[test]
fn linear_light_tracks_the_active_body_and_cloud_cover() {
    let morning = sample(8., 0.);
    assert_eq!(morning, Sky::default());
    let noon = sample(12., 0.);
    let storm = sample(12., 1.);
    let dusk = sample(18., 0.);
    let night = sample(20., 0.);
    for sky in [morning, noon, storm, dusk, night] {
        let data = Lighting::from(sky);
        assert_eq!(data.light[..3], sky.toward_light);
        assert_eq!(data.sky[..3], sky.solar);
        assert_eq!(data.sky[4..6], sky.drift);
        assert_eq!(data.sky[6..8], [sky.coverage, sky.storm]);
        assert_eq!(data.sky[11], sky.dusk);
        assert!(data.light[1] >= 0.);
        assert!(data.light[4..].iter().all(|x| *x >= 0. && x.is_finite()));
    }
    assert_eq!(night.toward_light, night.solar.map(|x| -x));
    assert!(Lighting::from(storm).light[4] < Lighting::from(noon).light[4] * 0.2);
    assert!(Lighting::from(dusk).light[4] < 0.001);
    assert!(Lighting::from(night).light[6] > Lighting::from(night).light[4]);
    assert!(Lighting::from(noon).sky[9] < noon.fog_color[1]);
}

const SIZE: [u32; 2] = [1024, 640];
const PLANE: usize = 1024 * 640 * 4;

fn means(shot: &[u8]) -> Result<[f64; 2]> {
    let (color, depth) = shot.split_at(PLANE);
    let mut total = [0u64; 2];
    let mut count = [0u64; 2];
    for (pixel, z) in color
        .as_chunks::<4>()
        .0
        .iter()
        .zip(depth.as_chunks::<4>().0)
    {
        let index = usize::from(*z != [0; 4]);
        total[index] += pixel[..3].iter().map(|&b| u64::from(b)).sum::<u64>();
        count[index] += 1;
    }
    ensure!(
        count.iter().all(|n| *n > 50000),
        "Insufficient sky or terrain: {count:?}"
    );
    Ok(std::array::from_fn(|i| {
        total[i] as f64 / (3 * count[i]) as f64
    }))
}

#[test]
#[ignore = "requires isolated Vulkan readback on the selected adapter"]
fn world_cycle() -> Result<()> {
    let (mut renderer, out) = probe::open("EXA_M10E_DIR", "cycle")?;
    let reader = probe::Reader::new(&renderer);
    let start = Startup::resolve(["--fov", "72"], &out, Some(&out), |k| {
        (k == "EXA_SAVE_PATH").then(|| out.join("world.bin").into_os_string())
    })?;
    let (mut game, _) = Controller::open(&start, Mode::Virtual)?;
    ensure!(game.set_identity_path(out.join("identity")));
    let _ = game.start(&start, settings::Mode::Demo)?;
    let deadline = Instant::now() + Duration::from_secs(30);
    loop {
        let _ = game.tick(1. / 60.);
        if renderer.update(&mut game)?.near_current() == 128 {
            break;
        }
        ensure!(Instant::now() < deadline, "Roaming terrain timeout");
        std::thread::sleep(Duration::from_millis(1));
    }
    let mut ground = crate::ground::Ground::default();
    ground.update(&game.frame());
    ensure!(renderer.update_items(&ground, true, 0.)?.drop_writes == 1);
    ensure!(renderer.install_materials(&Maps::load()?)?);
    let camera = game.camera().context("Missing camera")?;
    let capture = |name: &str, camera: Camera, renderer: &mut super::super::Renderer, sky: Sky| {
        renderer.set_sky(sky);
        reader.capture(&out, name, SIZE, |encoder, color, depth| {
            let (calls, _) = renderer.encode_with_items(encoder, color, depth, camera, SIZE, 0.)?;
            ensure!(calls.solid == calls.photo);
            Ok(())
        })
    };
    let landscape = Camera {
        eye: [33., 13., 39.],
        view: View {
            yaw: -0.52,
            pitch: -0.07,
        },
        ..camera
    };
    let morning = Sky::default();
    let base = capture("morning", landscape, &mut renderer, morning)?;
    let clear = means(&base)?;
    eprintln!("Morning sky and terrain: {clear:?}");
    for (name, sky) in [
        ("noon", sample(12., 0.)),
        ("storm", sample(12., 1.)),
        ("dusk", sample(17.85, 0.)),
        ("night", sample(20., 0.)),
        ("reset", morning),
    ] {
        let shot = capture(name, landscape, &mut renderer, sky)?;
        ensure!(shot[PLANE..] == base[PLANE..], "Depth changed at {name}");
        let light = means(&shot)?;
        eprintln!("{name} sky and terrain: {light:?}");
        match name {
            "storm" => ensure!(light[1] < clear[1] * 0.9),
            "night" => ensure!(light[0] < clear[0] * 0.6 && light[1] < clear[1] * 0.65),
            "reset" => ensure!(shot == base),
            _ => ensure!(shot != base),
        }
    }
    // Twelve hours later the moon must cross the same camera axis.
    let [x, y, z] = morning.toward_light;
    let view = View {
        yaw: x.atan2(-z),
        pitch: y.asin(),
    };
    let mut day_patch = 0.;
    for (name, sky) in [("sun", morning), ("moon", sample(20., 0.))] {
        let shot = capture(name, Camera { view, ..landscape }, &mut renderer, sky)?;
        let center = (320 * 1024 + 512) * 4;
        ensure!(shot[center..center + 3] == [255; 3], "Missing disk: {name}");
        ensure!(
            shot[center + 160..center + 163] != [255; 3],
            "Unbounded disk: {name}"
        );
        ensure!(shot[PLANE + center..PLANE + center + 4] == [0; 4]);
        let luminance = |offset: usize| {
            let rgb = &shot[center + offset * 4..][..3];
            (0.2126 * f32::from(rgb[0]) + 0.7152 * f32::from(rgb[1]) + 0.0722 * f32::from(rgb[2]))
                / 255.
        };
        let patch = luminance(120);
        eprintln!(
            "{name} luminance at center, 55 and 120 px: {} {} {patch}",
            luminance(0),
            luminance(55)
        );
        if name == "sun" {
            ensure!(luminance(0) > luminance(55) + 0.02);
            day_patch = patch;
        } else {
            ensure!(patch < day_patch && luminance(0) > patch + 0.1);
        }
    }
    let wind = Sky {
        drift: [1., 1.],
        ..morning
    };
    let shifted = capture("drift", landscape, &mut renderer, wind)?;
    ensure!(shifted[PLANE..] == base[PLANE..]);
    let changed = (0..PLANE)
        .step_by(4)
        .filter(|&i| {
            shifted[PLANE + i..PLANE + i + 4] == [0; 4] && shifted[i].abs_diff(base[i]) > 12
        })
        .count();
    eprintln!("Cloud pixels changed: {changed}");
    ensure!(changed > 10000);
    let _ = game.disconnect();
    renderer.reset(&mut game);
    ensure!(renderer.lighting.light == Lighting::default().light);
    Ok(())
}
