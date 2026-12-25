//! Run exclusively offline. Verify GPU completion by reading both attachments after submission.
use anyhow::{ensure, Result};
use exa_native_client::{
    input::{Button, Capture, Edge, Event, Mode},
    settings::{Mode as Launch, Startup},
    Controller,
};
use exa_native_renderer::{
    gpu::{Faults, Renderer},
    NEAR,
};
use std::{
    env, fs,
    path::{Path, PathBuf},
    thread,
    time::{Duration, Instant},
};
use wgpu as w;

mod readback;
use readback::{CaptureGpu, COLOR};

fn isolated() -> Result<PathBuf> {
    let target = Path::new(env!("CARGO_MANIFEST_DIR"))
        .join("../../target")
        .canonicalize()?;
    let root = PathBuf::from(env::var("EXA_M3C_DIR")?).canonicalize()?;
    ensure!(root.starts_with(&target) && root != target);
    let out = root.join("offscreen");
    fs::create_dir(&out)?;
    eprintln!("output={out:?}");
    Ok(out)
}

#[test]
#[ignore = "requires exclusive Vulkan hardware offscreen validation"]
fn live_demo() -> Result<()> {
    let out = isolated()?;
    let start = Startup::resolve(["--fov", "72"], &out, Some(&out), |k| {
        (k == "EXA_SAVE_PATH").then(|| out.join("world.bin").into_os_string())
    })?;
    let (mut game, file) = Controller::open(&start, Mode::Virtual)?;
    ensure!(game.set_identity_path(out.join("identity")));
    let _ = game.start(&start, Launch::Demo)?;
    ensure!(game.frame().demo);
    let _ = game.focus(true);
    let _ = game.event(Event::Button(Button::Left, Edge::Press), false);
    let _ = game.event(Event::Button(Button::Left, Edge::Release), true);
    ensure!(game.capture() == Capture::Captured);

    let expected = env::var("EXA_R10_ADAPTER")?;
    let instance = w::Instance::new(w::InstanceDescriptor {
        backends: w::Backends::VULKAN,
        ..w::InstanceDescriptor::new_without_display_handle()
    });
    let adapters = pollster::block_on(instance.enumerate_adapters(w::Backends::VULKAN));
    let Some(adapter) = adapters.iter().find(|a| {
        let i = a.get_info();
        i.name == expected
            && i.backend == w::Backend::Vulkan
            && matches!(
                i.device_type,
                w::DeviceType::DiscreteGpu | w::DeviceType::IntegratedGpu
            )
    }) else {
        anyhow::bail!("requested Vulkan hardware {expected} unavailable");
    };
    let info = adapter.get_info();
    eprintln!("{info:?}");
    fs::write(out.join("adapter.txt"), format!("{info:#?}"))?;
    let (device, queue) = pollster::block_on(adapter.request_device(&Default::default()))?;
    let faults = Faults::watch(&device);
    let mut renderer = Renderer::new(&device, &queue, faults.clone(), COLOR)?;
    let gpu = CaptureGpu {
        device: &device,
        queue: &queue,
        faults: &faults,
        out: &out,
    };
    let wide = [641, 361];
    let deadline = Instant::now() + Duration::from_secs(30);
    let mut partial = false;
    loop {
        let _ = game.tick(1. / 60.);
        let camera = game.camera().unwrap();
        let frame = renderer.update(&mut game)?;
        let count = frame.near_current();
        ensure!(frame.attempts <= 2 && count == renderer.terrain().residents());
        if !partial && renderer.terrain().surfaces().next().is_some() {
            ensure!(count < 128);
            eprintln!("partial_ready={count}");
            gpu.capture(&renderer, camera, wide, "partial")?;
            partial = true;
        }
        if count == 128 {
            ensure!(frame.near_columns() == 16 && frame.network.is_none());
            break;
        }
        ensure!(
            Instant::now() < deadline,
            "near terrain handoff timeout {count}"
        );
        thread::sleep(Duration::from_millis(1));
    }
    ensure!(partial && renderer.terrain().surfaces().count() == 16);
    let anchors = renderer.terrain().anchors().count();
    ensure!(anchors > 0);
    eprintln!("residents=128 nonempty=16 anchor_sections={anchors}");
    let camera = game.camera().unwrap();
    ensure!(camera.eye[0] == 28.5 && camera.eye[2] == 32.5 && camera.view.yaw == 0.);
    let front = gpu.capture(&renderer, camera, wide, "front")?;
    let tall = gpu.capture(&renderer, camera, [405, 493], "tall")?;
    // With odd dimensions the central ray hits the z=19 stone wall before the y=7 floor.
    let (sy, cy) = camera.view.yaw.sin_cos();
    let (sp, cp) = camera.view.pitch.sin_cos();
    let wall = (camera.eye[2] - 19.) / (cy * cp);
    let floor = (7. - camera.eye[1]) / sp;
    let x = camera.eye[0] + wall * sy * cp;
    let y = camera.eye[1] + wall * sp;
    ensure!((23.0..35.0).contains(&x) && (7.0..11.0).contains(&y));
    ensure!(floor > wall && wall > NEAR);
    eprintln!(
        "wall_hit=({x},{y},19) depth={} occluded_depth={}",
        NEAR / wall,
        NEAR / floor
    );
    front.verify(NEAR / wall)?;
    tall.verify(NEAR / wall)?;

    let dx = std::f64::consts::PI / (0.0025 * file.values.sensitivity());
    let _ = game.event(Event::Motion { dx, dy: 0. }, false);
    let _ = game.tick(1. / 60.);
    ensure!(renderer.update(&mut game)?.attempts == 0);
    let back = game.camera().unwrap();
    ensure!(back.view.yaw.cos() < -0.99999);
    ensure!(camera.eye[0] == back.eye[0] && camera.eye[2] == back.eye[2]);
    let distance = (7. - back.eye[1]) / back.view.pitch.sin();
    let z = back.eye[2] - distance * back.view.yaw.cos() * back.view.pitch.cos();
    ensure!(distance > wall && (32.5..64.).contains(&z));
    eprintln!("turned_floor_z={z} expected_depth={}", NEAR / distance);
    let turned = gpu.capture(&renderer, back, wide, "turned")?;
    turned.verify(NEAR / distance)?;
    ensure!(front.center_rgb != turned.center_rgb);

    let _ = game.disconnect();
    let cleared = renderer.update(&mut game)?;
    ensure!(cleared.changes.released.len() == 128 && cleared.visible().count() == 0);
    ensure!(renderer.terrain().residents() == 0 && renderer.terrain().anchors().count() == 0);
    let empty = gpu.capture(&renderer, camera, wide, "cleared")?;
    ensure!(empty.covered == 0);
    faults.check()?;
    eprintln!("released=128 validation_errors=0");
    Ok(())
}
