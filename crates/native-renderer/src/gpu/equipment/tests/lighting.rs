//! Fixed R7 viewpoints and measurement windows, rendered through the native scene.
use super::*;
use crate::{
    actors::Actors,
    gpu::{lighting::Lighting, probe, Camera, WorldView},
};
use exa_native_client::{input::View, settings::Shadow, weather::Sky};
use std::path::Path;

mod meter;

const SIZE: [u32; 2] = [1280, 800];
const PLANE: usize = 1280 * 800 * 4;
const SITES: [(&str, [f32; 3], [f32; 3]); 4] = [
    ("outdoor", [28.5, 8.58, 32.5], [28.5, 8.5, 21.]),
    ("shadow", [38.8, 9.8, 29.], [36.5, 8.2, 26.]),
    ("interior", [28.5, 8.8, 23.5], [26.5, 8.8, 18.5]),
    ("metal", [34., 10., 46.], [32., 8.4, 40.]),
];

#[derive(Clone, Copy)]
struct Pose {
    camera: Camera,
    devices: bool,
    ssr: bool,
    gi: bool,
}

fn pose(eye: [f32; 3], at: [f32; 3]) -> Pose {
    let [x, y, z] = (Vec3::from(at) - Vec3::from(eye)).to_array();
    let view = View {
        yaw: x.atan2(-z),
        pitch: y.atan2(x.hypot(z)),
    };
    Pose {
        camera: Camera {
            eye,
            view,
            fov_degrees: 72.,
        },
        devices: true,
        ssr: true,
        gi: true,
    }
}

fn targets() -> Result<Facility> {
    let mut w = world(41);
    let mut f = Facility::default();
    for x in [16, 32] {
        w.model
            .receive_aux(
                w.connection,
                ServerMessage::Chunk3d {
                    origin: [x, 0, 32],
                    blocks: vec![exa_protocol::AIR; 4096],
                },
            )
            .map_err(|e| anyhow::anyhow!("Lighting chunk rejected: {e:?}"))?;
    }
    let mut v = device(1, K::Vessel, [28, 7, 39]);
    v.tank_size = Some(exa_protocol::TankSize {
        diameter: 2,
        height: 3,
    });
    publish(
        &mut w,
        &mut f,
        &[
            v,
            device(2, K::Condenser, [31, 7, 39]),
            device(3, K::HeatExchanger, [35, 7, 39]),
        ],
    )?;
    Ok(f)
}

fn luminance(bytes: &[u8], x: usize, y: usize) -> f64 {
    let i = (y * 1280 + x) * 4;
    (0.2126 * f64::from(bytes[i])
        + 0.7152 * f64::from(bytes[i + 1])
        + 0.0722 * f64::from(bytes[i + 2]))
        / 255.
}

fn wall_detail(bytes: &[u8]) -> Result<()> {
    for (x, y, width, height) in [(25, 255, 220, 260), (650, 178, 430, 135)] {
        let mut low = 0;
        let mut edges = 0;
        let mut sum = 0;
        for j in y..y + height {
            let mut last = 0;
            for i in x..x + width {
                let value = (luminance(bytes, i, j) * 255.).round() as usize;
                low += usize::from(value <= 5);
                edges += usize::from(i > x && value.abs_diff(last) >= 4);
                last = value;
                sum += value;
            }
        }
        let n = width * height;
        eprintln!(
            "Interior ({x},{y}) mean={} low={low}/{n} edges={edges}",
            sum as f64 / n as f64
        );
        ensure!(
            low * 3 < n && edges * 20 > n && (7 * n..25 * n).contains(&sum),
            "Wall shading lost texture or contrast"
        );
    }
    Ok(())
}

fn difference(a: &[u8], b: &[u8], bare: Option<&[u8]>, threshold: usize) -> Result<()> {
    ensure!(
        a.len() == PLANE * 2 && b.len() == a.len() && a[PLANE..] == b[PLANE..],
        "Profile changed opaque depth"
    );
    let mut changed = 0;
    let mut metal = 0;
    let mut white = [0usize; 2];
    for y in (200..800).step_by(4) {
        for x in (128..1152).step_by(4) {
            let i = (y * 1280 + x) * 4;
            for (j, v) in [a, b].into_iter().enumerate() {
                white[j] += usize::from(luminance(v, x, y) > 0.99);
            }
            let delta = (0..3)
                .map(|c| usize::from(a[i + c].abs_diff(b[i + c])))
                .sum::<usize>();
            if delta >= 4 {
                changed += 1;
                let z = PLANE + i;
                if bare.is_some_and(|v| v[z..z + 4] != a[z..z + 4]) {
                    metal += 1;
                }
            }
        }
    }
    eprintln!("Changed {changed}/38400; changed equipment pixels {metal}; white {white:?}");
    ensure!(changed >= threshold && white[1] <= white[0] + 384);
    ensure!(bare.is_none() || metal >= 4, "Missing equipment reflection");
    Ok(())
}

fn sky(r: &mut Renderer, m: &meter::Meter, out: &Path) -> Result<()> {
    let eye = [28.5, 160., 32.5];
    let [x, y, z] = Sky::default().solar;
    let mut shots = Vec::new();
    for (name, dir) in [("sun", [x, y, z]), ("clouds", [-x, y, -z])] {
        let p = pose(eye, (Vec3::from(eye) + Vec3::from(dir)).to_array());
        m.advance(r, p, 96)?;
        shots.push(m.capture(r, p, out, name)?);
    }
    let core = luminance(&shots[0], 640, 400);
    let ring = luminance(&shots[0], 680, 400);
    let mut clipped = 0;
    let mut delta = 0.;
    for y in (0..400).step_by(4) {
        for x in (0..1280).step_by(4) {
            let v = luminance(&shots[1], x, y);
            clipped += usize::from(v > 0.99);
            delta += (v - luminance(&shots[1], 1279 - x, y)).abs();
        }
    }
    delta /= 32000.;
    eprintln!("Sun {core} ring {ring} clouds {delta} clipped {clipped}/32000");
    ensure!(core > ring + 0.025 && delta > 0.008 && clipped < 320);
    Ok(())
}

#[test]
fn uniform_darkening_and_lift_are_not_texture() {
    for value in [3, 12, 210] {
        assert!(wall_detail(&vec![value; PLANE]).is_err());
    }
}

#[test]
fn fixed_sites_and_models() -> Result<()> {
    ensure!(targets()?.devices().len() == 3);
    for (_, eye, at) in SITES {
        let camera = pose(eye, at).camera;
        let p = Projection::new(camera, SIZE)?;
        let clip = p.clip_from_relative * (Vec3::from(at) - p.eye).extend(1.);
        ensure!(clip.w > 0. && clip.x.abs() < 1e-5 && clip.y.abs() < 1e-5);
    }
    Ok(())
}

#[test]
#[ignore = "Requires exclusive Vulkan timestamps and a new EXA_M11L_DIR"]
fn review_profiles() -> Result<()> {
    let features = w::Features::TIMESTAMP_QUERY | w::Features::TIMESTAMP_QUERY_INSIDE_ENCODERS;
    let (mut r, out) = probe::open_with("EXA_M11L_DIR", "profiles", features)?;
    r.set_msaa(4, SIZE)?;
    r.set_shadows(Some(Shadow::High))?;
    r.set_indirect(true)?;
    let mut game = probe::roaming(&mut r, &out)?;
    let _ = r.update(&mut game)?;
    ensure!(r.indirect_ready(&game));
    r.install_equipment(Arc::new(Library::load()?))?;
    let uploads = r.update_equipment(&targets()?, true)?;
    ensure!(uploads.devices == 3 && uploads.meshes > 0);
    let m = meter::Meter::new(&r);
    r.material.options.weathering = false;
    for (site, eye, at) in SITES {
        let mut p = pose(eye, at);
        probe::settle(&mut r, p.camera, std::io::stderr())?;
        let mut previous = None;
        for name in ["before", "after", "daylight"] {
            let mut light = Lighting::from(Sky::default());
            p.ssr = name != "before";
            r.omit_reflections = !p.ssr;
            // Keep vegetation, wind deformation and material detail identical.
            // The historical views vary direct energy and reflection tracing.
            if name != "daylight" {
                light.light[3] = 0.;
                let energy = if p.ssr { 1.1 } else { 1. };
                let rgb = crate::miniatures::linear_rgb([1., 0.975, 0.92]);
                light.light[4..7].copy_from_slice(&rgb.map(|v| v * energy));
            }
            r.lighting = light;
            let shot = m.measure(&mut r, p, &out, &format!("{site}-{name}"))?;
            if site == "interior" && name == "daylight" {
                wall_detail(&shot)?;
            }
            if let Some(a) = previous.replace(shot) {
                difference(&a, previous.as_ref().unwrap(), None, 16)?;
            }
        }
    }
    sky(&mut r, &m, &out)?;
    let (_, eye, at) = SITES[3];
    let mut p = pose(eye, at);
    let bare = m.capture(
        &mut r,
        Pose {
            devices: false,
            ..p
        },
        &out,
        "bare",
    )?;
    for gi in [true, false] {
        r.set_indirect(gi)?;
        p.gi = gi;
        r.omit_reflections = true;
        let off = m.measure(
            &mut r,
            Pose { ssr: false, ..p },
            &out,
            &format!("metal-gi-{gi}-off"),
        )?;
        r.omit_reflections = false;
        let on = m.measure(&mut r, p, &out, &format!("metal-gi-{gi}-on"))?;
        difference(&off, &on, Some(&bare), 4)?;
        if gi {
            let yaw = p.camera.view.yaw;
            for frame in 0..72 {
                p.camera.view.yaw = yaw - frame as f32 * 0.006;
                if matches!(frame, 0 | 23 | 47 | 71) {
                    m.capture(&mut r, p, &out, &format!("edge-{frame}"))?;
                } else {
                    m.advance(&mut r, p, 1)?;
                }
            }
            p.camera.view.yaw = yaw;
        }
    }
    r.set_indirect(true)?;
    let _ = r.update(&mut game)?;
    ensure!(r.indirect_ready(&game));
    m.advance(&mut r, Pose { gi: true, ..p }, 37)?;
    let _ = game.disconnect();
    r.reset(&mut game);
    r.faults.check()
}
