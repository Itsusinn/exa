use super::*;
use crate::gpu::probe;
use anyhow::{ensure, Context, Result};
use weather::{Sky, Surface};

fn frame(surface: &Surface, revision: u64) -> weather::Projection<'_> {
    weather::Projection {
        surface,
        sample_revision: revision,
        exposure: 0.,
        weather: weather::Weather {
            seconds: 28801.25,
            cloud: 1.,
            wind: 0.8,
            rain: 1.,
            snow: 0.,
            wetness: 0.75,
        },
        // Hold the light fixed to isolate precipitation from sky changes.
        sky: Sky::default(),
        atmosphere: None,
        particles: [8192, 0, 768],
        weather_time: 1.25,
        water_daylight: Some(1.),
    }
}

fn surface(origin: [i32; 2], height: i32) -> Surface {
    Surface {
        origin,
        heights: [height; SIDE * SIDE],
        water: 0.,
        cold: 0.,
        forest: 0.,
        floor_id: String::new(),
    }
}

#[test]
fn signed_grid_replaces_pending_data_and_rejects_a_stale_camera() {
    let unknown = surface([-20, -90], -1);
    let mut roof = surface(unknown.origin, 12);
    roof.heights[SIDE] = 0;
    let mut cache = Weather::default();
    let a = frame(&unknown, 1);
    cache.sample(&a);
    assert!(cache.covers([-3.5, 6., -73.5]));
    assert!(cache.covers([-1.5, 6., -75.5]));
    assert!(!cache.covers([-1.49, 6., -73.5]));
    assert!(!cache.covers([-3.5, 6., -76.]));
    assert_eq!(cache.heights[0], -1);
    cache.sample(&frame(&roof, 2));
    assert_eq!(cache.heights[0], 12);
    assert_eq!(cache.heights[SIDE], 0);
    assert!(cache.dirty.swap(false, Ordering::Relaxed));
    cache.sample(&frame(&roof, 2));
    assert!(!cache.dirty.load(Ordering::Relaxed));
    let moved = surface([492, -90], 9);
    cache.sample(&frame(&moved, 2));
    assert!(cache.dirty.load(Ordering::Relaxed));
    assert_eq!(cache.heights[0], 9);
    assert!(!cache.covers([-3.5, 6., -73.5]));
    cache.clear();
    assert!(!cache.covers([508.5, 6., -73.5]));
    assert!(!cache.dirty.load(Ordering::Relaxed));
}

#[test]
fn bounded_batches_switch_to_snow_and_keep_residual_wetness() {
    let roof = surface([0, 0], 4);
    let mut f = frame(&roof, 3);
    let mut cache = Weather::default();
    f.particles = [u32::MAX; 3];
    cache.sample(&f);
    assert_eq!(cache.counts, [8192, 0, 768]);
    f.weather.rain = 0.;
    f.weather.snow = 1.;
    cache.sample(&f);
    assert_eq!(cache.counts, [0, 4096, 0]);
    assert_eq!(cache.params[5], 0.);
    f.weather.snow = 0.;
    f.water_daylight = None;
    cache.sample(&f);
    assert_eq!(cache.counts, [0; 3]);
    assert_eq!(cache.params[4..], [0.75, 0., 1., 0.]);
    f.weather.wetness = 0.;
    cache.sample(&f);
    assert!(cache.source.is_none());
    assert_eq!(cache.params, [0.; 8]);
    f.weather.rain = 1.;
    f.weather_time = f32::NAN;
    cache.sample(&f);
    assert!(cache.source.is_none());
}

const SIZE: [u32; 2] = [1024, 640];

fn delta(a: &[u8], b: &[u8], label: &str) -> Result<usize> {
    let plane = (SIZE[0] * SIZE[1] * 4) as usize;
    ensure!(a.len() == 2 * plane && b.len() == a.len());
    ensure!(a[plane..] == b[plane..], "Weather changed depth: {label}");
    let changed = a[..plane]
        .as_chunks::<4>()
        .0
        .iter()
        .zip(b[..plane].as_chunks::<4>().0)
        .filter(|(x, y)| x != y)
        .count();
    eprintln!("{label} changed pixels: {changed}");
    Ok(changed)
}

fn verify_wetness(camera: super::super::Camera, dry: &[u8], wet: &[u8]) -> Result<()> {
    use glam::Vec4;
    let p = Projection::new(camera, SIZE)?;
    let inverse = p.clip_from_relative.inverse();
    let mut counts = [0usize; 4];
    let (rgb, depth) = dry.split_at(dry.len() / 2);
    for (i, d) in depth.as_chunks::<4>().0.iter().enumerate() {
        let z = f32::from_le_bytes(*d);
        let j = i * 4;
        let changed = rgb[j..j + 3] != wet[j..j + 3];
        if z == 0. {
            ensure!(!changed, "Wetness on sky");
            continue;
        }
        let x = (i % 1024) as f32;
        let y = (i / 1024) as f32;
        let clip = Vec4::new((x + 0.5) / 512. - 1., 1. - (y + 0.5) / 320., z, 1.);
        let hit = inverse * clip;
        let world = hit.truncate() / hit.w + p.eye;
        if (world.y - 7.).abs() < 0.001 && (world.x - 28.5).abs() < 2. {
            if (19.1..20.9).contains(&world.z) {
                counts[0] += 1;
                ensure!(!changed, "Wetness beneath the plank roof");
            }
            if (22.0..26.9).contains(&world.z) {
                counts[1] += 1;
                counts[2] += usize::from(changed);
            }
        }
        if (world.x - 27.).abs() < 0.4 && (world.z - 29.).abs() < 0.4 && world.y > 7.01 {
            counts[3] += 1;
            ensure!(!changed, "Wetness on supplies");
        }
    }
    eprintln!("Covered, exposed, changed exposed, supplies pixels: {counts:?}");
    ensure!(
        counts[0] > 100 && counts[1] > 1000 && counts[2] * 10 > counts[1] * 9 && counts[3] > 100
    );
    Ok(())
}

#[test]
#[ignore = "requires isolated Vulkan readback on the selected adapter"]
fn precipitation_and_wet_surfaces() -> Result<()> {
    let (mut renderer, out) = probe::open("EXA_M10F_DIR", "weather")?;
    let reader = probe::Reader::new(&renderer);
    let mut game = probe::roaming(&mut renderer, &out)?;
    let mut cam = game.camera().context("Missing camera")?;
    cam.view.pitch = -0.28;
    let terrain =
        exa_client_session::presentation::weather::sample(game.frame().world, [28, 6, 32])
            .context("Missing walkable surface")?;
    ensure!(terrain.height(28, 32) == Some(7) && terrain.height(28, 19) == Some(12));
    let unknown = surface(terrain.origin, -1);
    let roof = surface(terrain.origin, 32);
    let stale = surface([terrain.origin[0] + 512, terrain.origin[1]], 7);
    let mut capture = |name: &str, input: Option<&weather::Projection<'_>>, counts: [u32; 3]| {
        renderer.set_weather(input);
        reader.capture(&out, name, SIZE, |encoder, color, depth| {
            let (draws, items) =
                renderer.encode_with_items(encoder, color, depth, cam, SIZE, 0.)?;
            ensure!(draws.precipitation == counts && draws.photo > 0 && items.calls > 0);
            Ok(())
        })
    };
    let dry = capture("dry", None, [0; 3])?;
    for (i, (name, s)) in [("unknown", &unknown), ("shelter", &roof), ("stale", &stale)]
        .into_iter()
        .enumerate()
    {
        let f = frame(s, i as u64);
        let shot = capture(
            name,
            Some(&f),
            if name == "stale" { [0; 3] } else { f.particles },
        )?;
        ensure!(shot == dry, "Weather leaked through {name}");
    }
    let mut f = frame(&terrain, 4);
    let rain = capture("rain", Some(&f), f.particles)?;
    ensure!(delta(&dry, &rain, "rain")? > 10000);
    f.particles[2] = 0;
    let falling = capture("falling", Some(&f), f.particles)?;
    ensure!(delta(&rain, &falling, "splashes")? > 10);
    f.weather.rain = 0.;
    f.particles = [0; 3];
    let wet = capture("wet", Some(&f), f.particles)?;
    ensure!(delta(&falling, &wet, "streaks")? > 500);
    ensure!(delta(&dry, &wet, "damp ground")? > 10000);
    verify_wetness(cam, &dry, &wet)?;
    f.weather.wetness = 0.;
    f.weather.snow = 0.5;
    f.particles = [0, 2048, 0];
    // Half-density flakes are often subpixel. Require sustained coverage and motion over four samples.
    let mut previous = None::<Vec<u8>>;
    let mut coverage = 0;
    let mut motion = 0;
    for name in ["snow", "snow-2", "snow-3", "snow-4"] {
        let snow = capture(name, Some(&f), f.particles)?;
        let visible = delta(&snow, &dry, name)?;
        ensure!(visible > 100 && visible < 5000, "Unexpected snow coverage");
        coverage += visible;
        if let Some(old) = previous {
            let moved = delta(&old, &snow, "motion")?;
            ensure!(moved > visible, "Stationary flakes");
            motion += moved;
        }
        previous = Some(snow);
        f.weather_time += 0.12;
        f.weather.seconds += 0.12;
    }
    ensure!(coverage > 500 && motion > 500);
    ensure!(capture("reset", None, [0; 3])? == dry);
    let _ = game.disconnect();
    renderer.reset(&mut game);
    Ok(())
}
