use super::*;
use crate::{controls::Controls, ui::Status};
use exa_client_runtime::{
    input::Mode,
    settings::{Mode as Launch, Startup},
};
use exa_desktop::Pointer;
use exa_renderer::facility::Devices;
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
    while matches!(scene.parts, Parts::Decoding(_)) {
        ensure!(start.elapsed() < Duration::from_secs(10), "Decode timeout");
        scene.tick(game)?;
        thread::yield_now();
    }
    Ok(())
}

#[test]
fn embedded_parts_survive_skipped_frames_reconnect_and_device_change() -> Result<()> {
    let (mut controls, startup) = demo()?;
    let mut scene = Equipment::new()?;
    finish(&mut scene, &controls.game)?;
    let Parts::Ready(library) = &scene.parts else {
        anyhow::bail!("Decoded library missing");
    };
    let library = Arc::clone(library);
    assert!(library.get("pipe_joint").is_some() && library.get("pump").is_some());
    // Simulate renderer version acceptance without a GPU or queue writes.
    let mut ticket = None;
    let mut draw = |scene: &mut Equipment, install: bool, replace: bool| -> Result<()> {
        let work = scene.upload(|parts, facility| {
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
    let mut scene = Equipment::start(move || {
        gate.recv()?;
        anyhow::bail!("Corrupt GLB")
    })?;
    scene.tick(&game)?;
    assert!(scene.facility.published());
    assert!(scene.upload(|_, _| unreachable!())?.is_none());
    scene.new_device();
    release.send(())?;
    let error = finish(&mut scene, &game).unwrap_err();
    assert!(format!("{error:#}").contains("Corrupt GLB"));
    scene.tick(&game)?;
    assert!(matches!(scene.parts, Parts::Failed));
    scene.new_device();
    assert!(scene.upload(|_, _| unreachable!())?.is_none());
    Ok(())
}

#[test]
fn failed_handoff_does_not_confirm_installation() -> Result<()> {
    let (controls, _) = demo()?;
    let mut scene = Equipment::new()?;
    finish(&mut scene, &controls.game)?;
    let result = scene.upload(|parts, facility| {
        assert!(parts.is_some() && facility.published());
        anyhow::bail!("Installation failed")
    });
    assert!(result.is_err() && matches!(scene.parts, Parts::Ready(_)));
    let result = scene.upload(|parts, facility| {
        assert!(parts.is_some());
        Ok(EquipmentUploads {
            devices: facility.devices().len() + 1,
            ..Default::default()
        })
    });
    assert!(result.is_err() && matches!(scene.parts, Parts::Ready(_)));
    scene.upload(|parts, facility| {
        assert!(parts.is_some());
        Ok(EquipmentUploads {
            devices: facility.devices().len(),
            ..Default::default()
        })
    })?;
    assert!(matches!(scene.parts, Parts::Installed(_)));
    Ok(())
}
