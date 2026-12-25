use crate::gpu::{probe, Camera, Renderer};
use anyhow::{ensure, Result};
use exa_client::{presentation::near::terrain_surfaces, session::Model};
use exa_native_client::{
    input::View,
    terrain::Geometry,
    weather::{Projection, Sky, Surface, Weather, SIDE},
};
use exa_protocol::{AIR, SAND, STONE, WATER};

const SIZE: [u32; 2] = [1280, 800];
const PLANE: usize = 1280 * 800 * 4;

// Translate the original shelf up by sixteen cells to leave room for a real bed.
fn basin(r: &mut Renderer, shelf: bool, wall: bool) -> Result<()> {
    let mut world = Model::default();
    for x in [-16, 0] {
        ensure!(world.terrain.apply_chunk([x, 0, -16], &[AIR; 4096]));
    }
    for x in -16..16 {
        for z in -16..0 {
            let level = if shelf && z >= -6 { 14 } else { 10 };
            world
                .terrain
                .set([x, level, z], if level == 14 { SAND } else { STONE });
            for y in level + 1..=15 {
                world.terrain.set([x, y, z], WATER);
            }
        }
    }
    r.terrain = Default::default();
    for x in [-16, 0] {
        let origin = [x, 0, -16];
        let (solid, mut water, _) = terrain_surfaces(&world, origin);
        // The open fixture only has a top and optionally one camera-facing edge.
        water
            .vertices
            .retain(|v| v.normal[1] == 1. || (wall && v.normal[2] == 1. && v.position[2] == 0.));
        ensure!(water.vertices.len() >= 16 * 16 * 6 && water.vertices.len().is_multiple_of(3));
        r.terrain.install_test_section(
            &r.device,
            origin,
            &Geometry::Near {
                solid,
                water,
                anchors: vec![],
            },
        )?;
    }
    Ok(())
}

fn camera([x, y, z]: [f32; 3], target: [f32; 3]) -> Camera {
    let dx = target[0] - x;
    let dz = target[2] - z;
    Camera {
        eye: [x, 16. + y, z],
        view: View {
            yaw: dx.atan2(-dz),
            pitch: (target[1] - y).atan2(dx.hypot(dz)),
        },
        fov_degrees: 72.,
    }
}

fn luminance(shot: &[u8], x: usize, y: usize) -> f32 {
    let offset = (1280 * y + x) * 4;
    let [r, g, b] = [0, 1, 2].map(|i| f32::from(shot[offset + i]) / 255.);
    0.2126 * r + 0.7152 * g + 0.0722 * b
}

fn patch(
    a: &[u8],
    b: &[u8],
    x: std::ops::Range<usize>,
    y: std::ops::Range<usize>,
    stride: usize,
) -> f32 {
    let mut sum = 0.;
    let mut count = 0;
    for j in y.step_by(stride) {
        for i in x.clone().step_by(stride) {
            sum += luminance(a, i, j) - luminance(b, i, j);
            count += 1;
        }
    }
    sum / count as f32
}

fn changed(a: &[u8], b: &[u8]) -> Result<usize> {
    ensure!(a[PLANE..] == b[PLANE..], "Water changed opaque depth");
    Ok(a[..PLANE]
        .as_chunks::<4>()
        .0
        .iter()
        .zip(b[..PLANE].as_chunks::<4>().0)
        .filter(|(x, y)| x != y)
        .count())
}

#[test]
#[ignore = "Requires guarded Vulkan water capture with a fresh EXA_M10P_DIR"]
fn multisampled_bed() -> Result<()> {
    let (mut r, out) = probe::open("EXA_M10P_DIR", "bed")?;
    let reader = probe::Reader::new(&r);
    basin(&mut r, true, true)?;
    let cam = camera([-1., 0.65, 0.5], [0., 0., -9.]);
    r.set_weather(None);
    r.set_msaa(4, SIZE)?;
    let mut shot = |name: &str, time: Option<f64>| {
        eprintln!("Encoding {name}");
        reader.capture(&out, name, SIZE, |enc, c, d| {
            r.set_water_surface(time.map(|_| d), time.unwrap_or_default())?;
            let draw = r.encode(enc, c, d, cam, SIZE)?;
            ensure!(draw.water == 2 && draw.solid == 2);
            Ok(())
        })
    };
    let a = shot("first", Some(1.))?;
    let b = shot("later", Some(2.))?;
    let waves = changed(&a, &b)?;
    eprintln!("Four-sample wave pixels: {waves}");
    ensure!(waves > 10000);
    let opaque = shot("opaque", None)?;
    ensure!(a[PLANE..] != opaque[PLANE..]);
    ensure!(a == shot("repeat", Some(1.))?);
    Ok(())
}

#[test]
#[ignore = "requires exclusive Vulkan water capture"]
fn shelf_walls_and_weather() -> Result<()> {
    let (mut renderer, out) = probe::open("EXA_M10G_DIR", "water")?;
    let reader = probe::Reader::new(&renderer);
    let capture = |r: &mut Renderer, name: &str, cam: Camera, time: Option<f64>| {
        reader.capture(&out, name, SIZE, |encoder, color, depth| {
            r.set_water_surface(time.map(|_| depth), time.unwrap_or_default())?;
            let draws = r.encode(encoder, color, depth, cam, SIZE)?;
            ensure!(draws.water == 2 && draws.solid == 2);
            Ok(())
        })
    };
    renderer.set_weather(None);
    basin(&mut renderer, true, false)?;
    let overhead = camera([0., 4., 1.], [0., 0., -4.]);
    let plain = capture(&mut renderer, "opaque", overhead, None)?;
    let shallow = capture(&mut renderer, "water", overhead, Some(0.))?;
    ensure!(plain[PLANE..] != shallow[PLANE..]);
    basin(&mut renderer, false, false)?;
    let deep = capture(&mut renderer, "deep", overhead, Some(0.))?;
    let contrast = patch(&shallow, &deep, 680..760, 400..480, 4);
    eprintln!("Shelf contrast: {contrast}");
    ensure!(contrast > 0.03);
    basin(&mut renderer, true, false)?;
    let grazing = camera([-1., 0.65, 0.5], [0., 0., -9.]);
    let sky = capture(&mut renderer, "grazing", grazing, Some(1.))?;
    let later = capture(&mut renderer, "later", grazing, Some(2.))?;
    let waves = changed(&sky, &later)?;
    eprintln!("Wave pixels: {waves}");
    ensure!(waves > 10000);
    renderer.lighting.water[3] = 0.;
    let dark = capture(&mut renderer, "no-sky", grazing, Some(1.))?;
    let reflection = patch(&sky, &dark, 320..960, 450..550, 2);
    eprintln!("Sky contrast: {reflection}");
    ensure!(reflection > 0.01 && changed(&sky, &dark)? > 10000);
    renderer.set_weather(None);
    let side = camera([0., 0.35, 2.], [0., -0.3, 0.]);
    let open = capture(&mut renderer, "open", side, Some(3.))?;
    basin(&mut renderer, true, true)?;
    let closed = capture(&mut renderer, "side", side, Some(3.))?;
    let difference = (luminance(&open, 640, 400) - luminance(&closed, 640, 400)).abs();
    eprintln!("Exposed wall contrast: {difference}");
    ensure!(difference > 0.02 && changed(&open, &closed)? > 1000);

    basin(&mut renderer, true, false)?;
    let mut grid = Surface {
        heights: [16; SIDE * SIDE],
        origin: [-16, -15],
        water: 1.,
        cold: 0.,
        forest: 0.,
        floor_id: String::new(),
    };
    for (id, height) in [("unknown", -1), ("roof", 24), ("rain", 16)]
        .into_iter()
        .enumerate()
    {
        grid.heights.fill(height.1);
        let sample = Projection {
            surface: &grid,
            sample_revision: id as u64,
            exposure: 0.,
            weather: Weather {
                seconds: 28801.,
                cloud: 1.,
                wind: 0.7,
                rain: 1.,
                snow: 0.,
                wetness: 0.,
            },
            sky: Sky::default(),
            atmosphere: None,
            particles: [0; 3],
            weather_time: 1.,
            water_daylight: Some(1.),
        };
        renderer.set_weather(Some(&sample));
        let shot = capture(&mut renderer, height.0, overhead, Some(0.))?;
        let delta = changed(&shallow, &shot)?;
        eprintln!("{} rain ring pixels: {delta}", height.0);
        if height.1 == 16 {
            ensure!(delta > 1000);
        } else {
            ensure!(delta == 0);
        }
    }
    renderer.set_weather(None);
    ensure!(capture(&mut renderer, "wrap", overhead, Some(3600.))? == shallow);
    Ok(())
}
