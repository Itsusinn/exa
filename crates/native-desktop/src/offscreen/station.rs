use super::*;
use crate::labels;
use exa_native_client::{
    controller::Camera,
    input::{Mode, View},
    settings::{self, Shadow, Startup},
    Controller, Flow,
};
use exa_native_renderer::{
    actors::Actors, components::Library, facility::Facility, gpu::WorldView, ground::Ground,
    materials::Maps,
};
use exa_native_ui::world_text::{DepthSampling, Mesh};
use std::{sync::Arc, thread};

#[path = "../../../render-wgpu/examples/replay_pair/desktop/station/panel.rs"]
mod panel;

const VIEWS: [(&str, [f32; 4]); 5] = [
    ("wired", [30.513344, 34.506603, 3.1440215, -0.14140254]),
    ("front", [30.49979, 31.706604, 3.1415675, -0.0940141]),
    ("east", [34.46005, 33.482105, 3.6875563, -0.10217904]),
    ("shutdown", [30.527868, 34.492844, 3.308509, -0.1391193]),
    ("reopened", [30.527868, 34.492844, 2.9845335, -0.1393407]),
];

// Only read the failed M13f run. Leave the locks, shader caches and original evidence alone.
fn copy_fixture(out: &Path) -> Result<()> {
    let source = Path::new(env!("CARGO_MANIFEST_DIR"))
        .join("../../target/r10-native-0000000000000000000001a2a137c04f/user");
    let mut files = vec![PathBuf::from("client.uuid"), PathBuf::from("world3d.bin")];
    for ext in ["chunks", "entities", "frontier", "industry", "players"] {
        let dir = PathBuf::from(format!("world3d.{ext}"));
        ensure!(source.join(&dir).symlink_metadata()?.is_dir());
        fs::create_dir(out.join(&dir))?;
        for file in fs::read_dir(source.join(&dir))? {
            let path = dir.join(file?.file_name());
            ensure!(path.extension().is_some_and(|e| e == "rkyv"));
            files.push(path);
        }
    }
    ensure!(files.len() == 11);
    for name in files {
        let src = source.join(&name);
        ensure!(src.symlink_metadata()?.is_file());
        let bytes = fs::read(src)?;
        fs::write(out.join(&name), &bytes)?;
        ensure!(fs::read(out.join(name))? == bytes);
    }
    Ok(())
}

fn load(screen: &mut Screen, game: &mut Controller) -> Result<Facility> {
    let _ = game.menu_presented();
    let _ = game.menu_presented();
    let mut facility = Facility::default();
    let r = &mut screen.renderer;
    let start = Instant::now();
    loop {
        let _ = game.tick(1. / 60.);
        ensure!(!game.frame().local_error, "Station startup failed");
        facility.update(game)?;
        let mesh = r.update(game)?;
        ensure!(mesh.near_error.is_none() && mesh.far_error.is_none());
        let ready = mesh.near_current() == 392 && mesh.work.near_pending == 0;
        ensure!(screen.queue.submit([]).is_some());
        screen.faults.check()?;
        if ready
            && r.indirect_ready(game)
            && facility.devices().len() == 15
            && [1, 5].iter().all(|id| {
                facility
                    .devices()
                    .get(id)
                    .is_some_and(|d| d.instruments().liquid_m3.is_some())
            })
        {
            ensure!(game.frame().connected && game.frame().local_running);
            return Ok(facility);
        }
        ensure!(
            start.elapsed() < Duration::from_secs(45),
            "Station timeout, devices={}",
            facility.devices().len()
        );
        thread::sleep(Duration::from_millis(5));
    }
}

fn stop(game: &mut Controller) -> Result<()> {
    let _ = game.request_exit();
    let start = Instant::now();
    loop {
        let _ = game.tick(0.);
        let f = game.frame();
        ensure!(!f.local_error, "Station save failed");
        if f.flow == Flow::Exited && !f.connected && !f.local_running && !f.shutdown_pending {
            return Ok(());
        }
        ensure!(
            start.elapsed() < Duration::from_secs(30),
            "Station shutdown timed out"
        );
        thread::sleep(Duration::from_millis(10));
    }
}

fn overlay(
    s: &mut Screen,
    camera: Camera,
    name: &str,
    sampling: DepthSampling,
    blocked: bool,
) -> Result<Vec<u8>> {
    // Restore the same pre-UI scene to make the comparison independent of GI history.
    let mut encoder = s.device.create_command_encoder(&Default::default());
    encoder.copy_texture_to_texture(
        s.scene.as_image_copy(),
        s.color.as_image_copy(),
        s.scene.size(),
    );
    if blocked {
        drop(encoder.begin_render_pass(&w::RenderPassDescriptor {
            depth_stencil_attachment: Some(w::RenderPassDepthStencilAttachment {
                view: &s.depth,
                depth_ops: Some(w::Operations {
                    load: w::LoadOp::Clear(0.05),
                    store: w::StoreOp::Store,
                }),
                stencil_ops: None,
            }),
            ..Default::default()
        }));
    }
    let ground = Ground::default();
    let mut mesh = Mesh::default();
    let frame = labels::Frame {
        source: Some(labels::Source::new(
            Some(&s.renderer),
            &ground,
            camera,
            SIZE,
            sampling,
        )?),
        mesh: &mut mesh,
        depth: Some(&s.depth),
    };
    let mut raw = egui::RawInput {
        screen_rect: Some(egui::Rect::from_min_size(
            Default::default(),
            egui::vec2(1024., 640.),
        )),
        ..Default::default()
    };
    raw.viewports
        .get_mut(&raw.viewport_id)
        .unwrap()
        .native_pixels_per_point = Some(1.25);
    let mut output = s
        .ctx
        .run_pass(raw, labels::begin(frame.mesh, frame.source.as_ref()));
    let quads = s.painter.paint_with_world(
        &s.ctx,
        &mut output,
        &mut encoder,
        &s.color.create_view(&Default::default()),
        frame.depth.context("Missing scene depth")?,
        frame.mesh,
    )?;
    eprintln!("{name} rows={} quads={quads}", frame.mesh.labels());
    ensure!((frame.mesh.labels() == 0) == (quads == 0));
    if camera.fov_degrees == 72. {
        ensure!(frame.mesh.labels() == 16);
    }
    s.capture(encoder, &s.color, name)
}

// Use the station review geometry, independent of the renderer's label positions.
fn measure(data: &[u8], camera: Camera, origin: f64) -> panel::Panel {
    let sine = 0.48_f64 / 0.87;
    let point = [
        origin + 1. + 0.88 * sine,
        49.61,
        41. - 0.88 * (1. - sine * sine).sqrt(),
    ];
    let [x, y, z] = std::array::from_fn(|i| point[i] - f64::from(camera.eye[i]));
    let (s, c) = f64::from(camera.view.yaw).sin_cos();
    let (p, q) = f64::from(camera.view.pitch).sin_cos();
    let forward = x * s - z * c;
    let scale = 400. / 36_f64.to_radians().tan() / (forward * q + y * p);
    let u = (640. + scale * (x * c + z * s)) as usize;
    let v = (400. - scale * (y * q - forward * p)) as usize;
    panel::Panel::measure(
        data.as_chunks::<4>()
            .0
            .as_chunks::<1280>()
            .0
            .iter()
            .skip(v - 15)
            .take(31)
            .map(|row| &row[u - 21..u + 22]),
    )
}

fn draw(
    s: &mut Screen,
    facility: &Facility,
    actors: &Actors,
    camera: Camera,
    name: &str,
) -> Result<Vec<u8>> {
    let uploads = s
        .renderer
        .update_equipment_at(facility, true, Some(camera.eye))?;
    ensure!(uploads.devices == 15);
    if name != "wired" {
        ensure!(uploads.models_built == 0 && uploads.mesh_bytes == 0);
    }
    let mut encoder = s.device.create_command_encoder(&Default::default());
    let (draws, _, equipment) = s.renderer.encode_world(
        &mut encoder,
        &s.scene.create_view(&Default::default()),
        &s.depth,
        WorldView {
            camera,
            size: SIZE,
            seconds: 0.,
            equipment: true,
            actors,
        },
    )?;
    eprintln!("{name} {uploads:?} {equipment:?} {draws:?}");
    ensure!(
        draws.samples == 4 && draws.photo > 0 && draws.indirect.active && draws.shadows.layers == 4
    );
    ensure!(equipment.solid_parts > 0 && equipment.preview_parts == 0);
    s.capture(encoder, &s.scene, &format!("{name}-base"))
}

fn inspect(s: &mut Screen, facility: &Facility) -> Result<()> {
    let actors = Actors::new(true, true);
    for (name, [x, z, yaw, pitch]) in VIEWS {
        let camera = Camera {
            eye: [x, 49.582, z],
            view: View { yaw, pitch },
            fov_degrees: 72.,
        };
        let base = draw(s, facility, &actors, camera, name)?;
        let control = overlay(
            s,
            camera,
            &format!("{name}-center"),
            DepthSampling::Center,
            false,
        )?;
        let fixed = overlay(s, camera, name, DepthSampling::Msaa4(SIZE), false)?;
        let blocked = overlay(
            s,
            camera,
            &format!("{name}-blocked"),
            DepthSampling::Msaa4(SIZE),
            true,
        )?;
        ensure!(blocked == base, "Text leaked through foreground in {name}");
        for origin in [27., 32.] {
            let bare = measure(&base, camera, origin);
            let old = measure(&control, camera, origin);
            let panel = measure(&fixed, camera, origin);
            eprintln!("{name} tank={origin} base={bare:?} center={old:?} corrected={panel:?}");
            ensure!(
                bare.ink == 0
                    && if name == "east" {
                        old.ink >= 2
                    } else {
                        old.ink == 0
                    }
            );
            ensure!(panel.complete(), "{name} tank={origin} {panel:?}");
        }
    }
    distance(s, facility, &actors)
}

// Approach the same mount from both directions. Use a narrow test lens to
// separate glyph pixels from individual bars even at the far threshold.
fn distance(s: &mut Screen, facility: &Facility, actors: &Actors) -> Result<()> {
    let sine = 0.48_f32 / 0.87;
    let center = [
        33. + 0.88 * sine,
        49.61,
        41. - 0.88 * (1. - sine * sine).sqrt(),
    ];
    // Keep the line of sight above the station perimeter wall.
    let pitch = -0.45_f32;
    let yaw = std::f32::consts::PI + sine.asin();
    let direction = [
        yaw.sin() * pitch.cos(),
        pitch.sin(),
        -yaw.cos() * pitch.cos(),
    ];
    for (name, distance, visible) in [
        ("leave-band", 14., true),
        ("leave-edge", 14.99, true),
        ("outside", 15.01, false),
        ("enter-band", 14., false),
        ("enter-edge", 13.01, false),
        ("inside", 12.99, true),
        ("return-band", 14., true),
    ] {
        let camera = Camera {
            eye: std::array::from_fn(|i| center[i] - direction[i] * distance),
            view: View { yaw, pitch },
            fov_degrees: 18.,
        };
        let base = draw(s, facility, actors, camera, name)?;
        let rows = s
            .renderer
            .equipment_labels()
            .filter(|(_, at, _)| at.x == 32.)
            .filter(|(_, _, rows)| rows.len() == 5)
            .count();
        ensure!(rows == usize::from(visible), "{name} visible panels={rows}");
        let labels = overlay(s, camera, name, DepthSampling::Msaa4(SIZE), false)?;
        let mut dark = 0;
        let mut changed = 0;
        let mut ink = 0;
        let mut steel = 0;
        // Use the upper and middle rows of the panel. The lower edge can
        // overlap the dark circumferential seam on the bare tank shell.
        for y in 365..416 {
            for x in 622..658 {
                let i = (y * 1280 + x) * 4;
                let [r, g, b, _] = labels[i..i + 4] else {
                    unreachable!()
                };
                steel += usize::from(r > 145 && g > r && b > g);
                dark += usize::from(r < 55 && g < 70 && b < 80);
                if base[i..i + 4] != labels[i..i + 4] {
                    changed += 1;
                    ink += usize::from(r > 185 && g > r && g > b && r.abs_diff(b) <= 8);
                }
            }
        }
        eprintln!(
            "{name} distance={distance} visible={visible} dark={dark} steel={steel} changed={changed} ink={ink}"
        );
        if visible {
            ensure!(dark >= 1000 && changed > 0 && ink >= 2);
        } else {
            ensure!(dark == 0 && changed == 0 && steel == 36 * 51);
        }
    }
    Ok(())
}

#[test]
#[ignore = "Requires the failed M13f station, isolated hardware Vulkan and Chinese fonts"]
fn station_panels() -> Result<()> {
    let out = directory("EXA_STATION_GPU_DIR", "station")?;
    copy_fixture(&out)?;
    let identity = out.join("client.uuid");
    let original = fs::read(&identity)?;
    let start = Startup::resolve(["--fov", "72"], &out, Some(&out), |key| {
        (key == "EXA_SAVE_PATH").then(|| out.join("world3d.bin").into_os_string())
    })?;
    let mut s = Screen::open(out)?;
    s.renderer.install_equipment(Arc::new(Library::load()?))?;
    ensure!(s.renderer.install_materials(&Maps::load()?)?);
    s.renderer.set_weather(None);
    s.renderer.set_shadows(Some(Shadow::High))?;
    s.renderer.set_indirect(true)?;
    s.renderer.set_msaa(4, SIZE)?;
    s.renderer.set_water_surface(Some(&s.depth), 0.)?;
    let (mut game, _) =
        Controller::open_with_launcher(&start, Mode::Virtual, exa_local_server::start)?;
    ensure!(game.set_identity_path(identity.clone()));
    let _ = game.start(&start, settings::Mode::Survival)?;
    let result = load(&mut s, &mut game).and_then(|f| inspect(&mut s, &f));
    let stopped = stop(&mut game);
    result?;
    stopped?;
    ensure!(fs::read(identity)? == original);
    let cleared = s.renderer.update(&mut game)?;
    ensure!(cleared.visible().next().is_none() && cleared.network.is_none());
    s.renderer.update_equipment(&Facility::default(), true)?;
    ensure!(
        s.renderer.terrain().residents() == 0 && s.renderer.equipment_labels().next().is_none()
    );
    s.faults.check()
}
