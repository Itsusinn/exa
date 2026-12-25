use super::*;
use crate::{controls::Controls, ui::Status};
use exa_desktop::Pointer;
use exa_native_client::{
    input::Mode,
    settings::{Mode as Launch, Startup},
};
use exa_native_renderer::facility::Devices;
use std::{
    path::Path,
    time::{Duration, Instant, SystemTime, UNIX_EPOCH},
};

struct NoPointer;

impl Pointer for NoPointer {
    fn grab(&self) -> Result<(), String> {
        panic!("Virtual input cannot capture the system cursor")
    }

    fn restore(&self) -> Result<(), String> {
        panic!("Virtual input cannot modify the system cursor")
    }
}

fn demo() -> Result<(Controls, Startup)> {
    let nonce = SystemTime::now().duration_since(UNIX_EPOCH)?.as_nanos();
    let root = Path::new(env!("CARGO_MANIFEST_DIR"))
        .join("../../target")
        .join(format!("equipment-{}-{nonce}", std::process::id()));
    let startup = Startup::resolve(["--demo"], &root, Some(&root), |key| {
        (key == "EXA_SAVE_PATH").then(|| root.join("world.bin").into_os_string())
    })?;
    let (game, settings) = Controller::open(&startup, Mode::Virtual)?;
    let ui = Status::new(&startup, settings, Mode::Virtual);
    let mut controls = Controls::new(game, Mode::Virtual, ui);
    controls.focus(true, &NoPointer);
    controls.tick_world(1. / 30., &NoPointer);
    Ok((controls, startup))
}

fn finish(scene: &mut Equipment, game: &Controller) -> Result<()> {
    let start = Instant::now();
    while scene.pending.is_some() {
        ensure!(start.elapsed() < Duration::from_secs(10), "Decode timeout");
        scene.tick(game)?;
        thread::yield_now();
    }
    Ok(())
}

#[test]
fn embedded_parts_survive_skipped_frames_reconnect_and_device_change() -> Result<()> {
    let (mut controls, startup) = demo()?;
    let mut scene = Equipment::new(false)?;
    finish(&mut scene, &controls.game)?;
    let library = scene.library.clone().unwrap();
    assert!(library.get("pipe_joint").is_some() && library.get("pump").is_some());
    // Simulate renderer version acceptance without a GPU or queue writes.
    let mut ticket = None;
    let mut draw = |scene: &mut Equipment, install: bool, replace: bool| -> Result<()> {
        let work = scene.upload(|parts, facility, v5| {
            assert!(!v5);
            assert_eq!(parts.is_some(), install);
            if let Some(parts) = parts {
                assert!(Arc::ptr_eq(&parts, &library));
                ticket = None;
            }
            assert!(matches!(
                (replace, facility.changes(ticket).devices),
                (true, Devices::Replace) | (false, Devices::Keep)
            ));
            ticket = Some(facility.revision());
            Ok(EquipmentUploads {
                devices: facility.devices().len(),
                ..Default::default()
            })
        })?;
        assert!(work.is_some());
        Ok(())
    };
    assert!(scene.facility.published());
    draw(&mut scene, true, true)?;
    controls.tick_world(1. / 30., &NoPointer);
    scene.tick(&controls.game)?;
    draw(&mut scene, false, false)?;
    for _ in 0..2 {
        let _ = controls.game.disconnect();
        controls.tick_world(1. / 30., &NoPointer);
        scene.tick(&controls.game)?;
        assert!(!scene.facility.published() && scene.facility.devices().is_empty());
        let _ = controls.game.start(&startup, Launch::Demo)?;
        controls.tick_world(1. / 30., &NoPointer);
        scene.tick(&controls.game)?;
        assert!(scene.facility.published());
    }
    draw(&mut scene, false, true)?;
    scene.new_device();
    draw(&mut scene, true, true)?;
    let _ = controls.game.disconnect();
    controls.tick_world(1. / 30., &NoPointer);
    scene.tick(&controls.game)?;
    draw(&mut scene, false, true)
}

#[test]
fn pending_and_failed_loads_never_install() -> Result<()> {
    let (controls, _) = demo()?;
    let game = controls.game;
    let (release, gate) = mpsc::channel();
    let mut scene = Equipment::start(true, move || {
        gate.recv()?;
        anyhow::bail!("Corrupt GLB")
    })?;
    scene.tick(&game)?;
    assert!(scene.facility.published());
    assert!(scene.upload(|_, _, _| unreachable!())?.is_none());
    scene.new_device();
    release.send(())?;
    let error = finish(&mut scene, &game).unwrap_err();
    assert!(format!("{error:#}").contains("Corrupt GLB"));
    scene.tick(&game)?;
    assert!(scene.pending.is_none() && !scene.installed);
    assert!(scene.upload(|_, _, _| unreachable!())?.is_none());
    Ok(())
}

#[test]
fn failed_handoff_does_not_confirm_installation() -> Result<()> {
    let (controls, startup) = demo()?;
    let mut scene = Equipment::new(startup.features.v5)?;
    finish(&mut scene, &controls.game)?;
    let result = scene.upload(|parts, facility, v5| {
        assert!(parts.is_some() && facility.published() && v5);
        anyhow::bail!("Installation failed")
    });
    assert!(result.is_err() && !scene.installed);
    let result = scene.upload(|parts, facility, _| {
        assert!(parts.is_some());
        Ok(EquipmentUploads {
            devices: facility.devices().len() + 1,
            ..Default::default()
        })
    });
    assert!(result.is_err() && !scene.installed);
    Ok(())
}
