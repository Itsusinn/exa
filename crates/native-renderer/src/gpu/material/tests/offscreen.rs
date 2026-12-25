use super::*;
use crate::{gpu::Faults, NEAR};
use anyhow::Context;
use exa_native_client::{
    controller::Camera,
    input::{Mode, View},
    settings::{Mode as Launch, Startup},
    Controller,
};
use std::{
    env, fs,
    path::{Path, PathBuf},
    time::{Duration, Instant},
};
use w::util::DeviceExt;

mod read;
mod surface;
use read::{capture, Gallery, Shot};

const COLOR: w::TextureFormat = w::TextureFormat::Rgba8UnormSrgb;

fn open(out: &Path) -> Result<Renderer> {
    let name = env::var("EXA_R10_ADAPTER")?;
    ensure!(name == "AMD Radeon RX 7900 XTX");
    let instance = w::Instance::new(w::InstanceDescriptor {
        backends: w::Backends::VULKAN,
        ..w::InstanceDescriptor::new_without_display_handle()
    });
    let adapters = pollster::block_on(instance.enumerate_adapters(w::Backends::VULKAN));
    let adapter = adapters
        .iter()
        .find(|a| {
            let info = a.get_info();
            info.backend == w::Backend::Vulkan
                && info.name == name
                && info.device_type == w::DeviceType::DiscreteGpu
        })
        .context("requested discrete GPU unavailable")?;
    fs::write(
        out.join("adapter.txt"),
        format!("{:#?}", adapter.get_info()),
    )?;
    let (device, queue) = pollster::block_on(adapter.request_device(&Default::default()))?;
    Renderer::new(&device, &queue, Faults::watch(&device), COLOR)
}

fn demo(r: &mut Renderer, out: &Path, maps: &Maps) -> Result<()> {
    let start = Startup::resolve(["--fov", "72"], out, Some(out), |k| {
        (k == "EXA_SAVE_PATH").then(|| out.join("world.bin").into_os_string())
    })?;
    let (mut game, _) = Controller::open(&start, Mode::Virtual)?;
    ensure!(game.set_identity_path(out.join("identity")));
    let _ = game.start(&start, Launch::Demo)?;
    let deadline = Instant::now() + Duration::from_secs(30);
    loop {
        let _ = game.tick(1. / 60.);
        if r.update(&mut game)?.near_current() == 128 {
            break;
        }
        ensure!(Instant::now() < deadline, "roaming terrain timeout");
        std::thread::sleep(Duration::from_millis(1));
    }
    ensure!(game.frame().demo && r.terrain().surfaces().count() == 16);
    let mut ground = crate::ground::Ground::default();
    ground.update(&game.frame().render());
    ensure!(r.update_items(&ground, true, 0.)?.drop_writes == 1);
    let camera = game.camera().context("roaming camera")?;
    let fallback = capture(r, out, None, camera, "demo-before")?;
    ensure!(r.install_materials(maps)? && r.materials_ready());
    ensure!(!r.install_materials(maps)?);
    let full = capture(r, out, None, camera, "demo-photo")?;
    ensure!(full.compare(&fallback, "demo", 4) > 10000);
    let wall = (camera.eye[2] - 19.) / camera.view.pitch.cos();
    ensure!((full.depth_at(512, 256) - NEAR / wall).abs() < 1e-6);
    let supplies = Camera {
        eye: [27., 7.28, 30.5],
        view: View { yaw: 0., pitch: 0. },
        ..camera
    };
    let item = capture(r, out, None, supplies, "supplies-photo")?;
    ensure!(item.depth_at(512, 256) > NEAR / 1.5);
    r.set_material_options(MaterialOptions {
        enabled: false,
        ..Default::default()
    });
    let off = capture(r, out, None, camera, "demo-off")?;
    ensure!(fallback.compare(&off, "fallback", 0) == 0);
    let item_off = capture(r, out, None, supplies, "supplies-off")?;
    ensure!(item.compare(&item_off, "supplies", 4) > 10000);
    ensure!(item.rgb(512, 256) == item_off.rgb(512, 256));
    r.set_material_options(MaterialOptions::default());
    let mut steps = camera;
    steps.eye = [38.8, 9.8, 29.0];
    steps.view.yaw = (-2.3f32).atan2(3.0);
    steps.view.pitch = (-1.6f32).atan2(2.3f32.hypot(3.0));
    let detail = capture(r, out, None, steps, "steps")?;
    r.set_material_options(MaterialOptions {
        contact_ao: false,
        ..Default::default()
    });
    let flat = capture(r, out, None, steps, "steps-no-ao")?;
    ensure!(detail.compare(&flat, "steps-ao", 2) > 100);
    r.set_material_options(MaterialOptions::default());
    let _ = game.disconnect();
    ensure!(r.update(&mut game)?.visible().count() == 0);
    ensure!(r.materials_ready());
    Ok(())
}

// Viewed from -Z toward +Z, columns run right to left. Leave margins around bevels and adjacent cells.
fn blocks(full: &Shot, flat: &Shot, averaged: &Shot) -> Result<()> {
    for (row, blocks) in ROWS.iter().enumerate() {
        for (col, &id) in blocks.iter().enumerate() {
            let x = 960 - 128 * col;
            let y = 448 - 128 * row;
            // Measure only the lower half of the slab to avoid gaps and top faces.
            let (y, radius) = if id == ROAD_LANDING {
                (y + 32, 20)
            } else {
                (y, 40)
            };
            let mut rgb = [0usize; 3];
            let mut normals = 0;
            let mut texture = 0;
            for yy in y - radius..y + radius {
                for xx in x - 40..x + 40 {
                    ensure!((full.depth_at(xx, yy) - NEAR / 4.).abs() < 1e-6);
                    let a = full.rgb(xx, yy);
                    for i in 0..3 {
                        rgb[i] += a[i] as usize;
                    }
                    let changed = |s: &Shot| (0..3).any(|i| a[i].abs_diff(s.rgb(xx, yy)[i]) > 2);
                    normals += usize::from(changed(flat));
                    texture += usize::from(changed(averaged));
                }
            }
            let mean = rgb.map(|sum| sum / (160 * radius));
            eprintln!("id={id} x={x} y={y} mean={mean:?} normal={normals} albedo={texture}");
            if row == 3 || matches!(id, SAND | CLAY | SNOW | ICE | LEAVES | GRASS) {
                ensure!(normals > 16, "block {id} lacks normal variation");
            }
            if row == 3 || matches!(id, LEAVES | GRASS) {
                ensure!(texture > 100, "block {id} lacks diffuse texture");
            }
            if id == SNOW {
                ensure!(mean[2] > 140);
            }
            if id == ICE {
                ensure!(mean[2] > mean[0] + 20);
            }
        }
    }
    Ok(())
}

#[test]
#[ignore = "requires exclusive RX 7900 XTX Vulkan offscreen validation"]
fn terrain_materials() -> Result<()> {
    let target = PathBuf::from(env!("CARGO_MANIFEST_DIR"))
        .join("../../target")
        .canonicalize()?;
    let root = PathBuf::from(env::var("EXA_M3F2_DIR")?).canonicalize()?;
    ensure!(root.starts_with(&target) && root != target);
    let out = root.join("materials");
    fs::create_dir(&out)?;
    let mut maps = Maps::load()?;
    let mut renderer = open(&out)?;
    ensure!(!renderer.materials_ready());
    let last = maps.granular.pop().unwrap();
    ensure!(renderer.install_materials(&maps).is_err() && !renderer.materials_ready());
    renderer.faults.check()?;
    maps.granular.push(last);
    demo(&mut renderer, &out, &maps)?;

    let data = gallery()?;
    let scene = Gallery {
        buffer: renderer
            .device
            .create_buffer_init(&w::util::BufferInitDescriptor {
                label: Some("material wall across signed section coordinates"),
                contents: bytemuck::cast_slice(&data),
                usage: w::BufferUsages::VERTEX,
            }),
        count: data.len() as u32,
    };
    let front = Camera {
        eye: [0., 4., -6.],
        view: View {
            yaw: std::f32::consts::PI,
            pitch: 0.,
        },
        fov_degrees: 2. * 0.5f32.atan().to_degrees(),
    };
    let close = Camera {
        eye: [1., 5.6, -3.25],
        ..front
    };
    let oblique = Camera {
        eye: [5., 8., 3.],
        view: View {
            yaw: -0.84,
            pitch: -0.46,
        },
        ..front
    };
    let shot = |r: &Renderer, camera, name| capture(r, &out, Some(&scene), camera, name);
    let full = shot(&renderer, front, "wall")?;
    ensure!((full.depth_at(512, 256) - NEAR / 4.).abs() < 1e-6);
    let side = shot(&renderer, oblique, "side")?;
    let zoom = shot(&renderer, close, "close")?;
    let defaults = MaterialOptions::default();
    renderer.set_material_options(MaterialOptions {
        normals: false,
        ..defaults
    });
    let flat = shot(&renderer, front, "wall-flat")?;
    ensure!(full.compare(&flat, "normal", 3) > 10000);
    renderer.set_material_options(MaterialOptions {
        microdetail: false,
        ..defaults
    });
    let smooth = shot(&renderer, close, "close-smooth")?;
    ensure!(zoom.compare(&smooth, "micro", 1) > 1000);
    renderer.set_material_options(MaterialOptions {
        organic_detiling: false,
        ..defaults
    });
    let tiled = shot(&renderer, front, "wall-tiled")?;
    ensure!(full.compare(&tiled, "organic", 3) > 5000);
    renderer.set_material_options(MaterialOptions {
        v4: false,
        ..defaults
    });
    let old = shot(&renderer, front, "wall-no-v4")?;
    ensure!(full.compare(&old, "v4", 3) > 5000);
    renderer.set_material_options(MaterialOptions {
        bevel: false,
        ..defaults
    });
    let sharp = shot(&renderer, oblique, "side-sharp")?;
    ensure!(side.compare(&sharp, "bevel", 3) > 200);
    renderer.set_material_options(MaterialOptions {
        weathering: false,
        ..defaults
    });
    let clean = shot(&renderer, close, "close-clean")?;
    ensure!(zoom.compare(&clean, "weathering", 0) > 100);

    // Rebuild from the same CPU data. Check the uninstalled state and then verify stability pixel by pixel.
    let rebuild = |r: &Renderer| Renderer::new(&r.device, &r.queue, r.faults.clone(), COLOR);
    let mut next = rebuild(&renderer)?;
    ensure!(!next.materials_ready());
    ensure!(next.install_materials(&maps)?);
    let repeat = shot(&next, front, "wall-rebuilt")?;
    ensure!(full.compare(&repeat, "rebuild", 0) == 0);
    // Replace diffuse with the per-layer 1x1 mean while retaining normals and roughness.
    for levels in &mut maps.color {
        let avg: [u8; 4] = levels.last().unwrap().as_slice().try_into()?;
        for level in levels {
            level.as_chunks_mut::<4>().0.fill(avg);
        }
    }
    let mut control = rebuild(&next)?;
    ensure!(control.install_materials(&maps)?);
    let averaged = shot(&control, front, "wall-mean")?;
    ensure!(full.compare(&averaged, "albedo", 3) > 10000);
    blocks(&full, &flat, &averaged)?;
    control.faults.check()
}
