use super::*;
use crate::{controls::Controls, ui::Status};
use exa_desktop::Pointer;
use exa_native_client::{input::Mode, settings::Mode as Launch, Controller, Flow};
use exa_native_renderer::{
    ground::{Drops, Revision},
    miniatures,
};
use std::{
    path::Path,
    time::{Duration, SystemTime, UNIX_EPOCH},
};

struct NoPointer;

impl Pointer for NoPointer {
    fn grab(&self) -> Result<(), String> {
        panic!("Must not capture the mouse")
    }

    fn restore(&self) -> Result<(), String> {
        panic!("Must not modify the system cursor")
    }
}

fn demo(v6: bool) -> (Controls, Startup) {
    let stamp = SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .unwrap()
        .as_nanos();
    let dir = Path::new(env!("CARGO_MANIFEST_DIR"))
        .join("../../target")
        .join(format!("ground-{}-{stamp}", std::process::id()));
    let startup = Startup::resolve(["--demo"], &dir, Some(&dir), |key| match key {
        "EXA_SAVE_PATH" => Some(dir.join("world.bin").into_os_string()),
        "EXA_V6" if !v6 => Some("0".into()),
        _ => None,
    })
    .unwrap();
    let (game, settings) = Controller::open(&startup, Mode::Virtual).unwrap();
    let ui = Status::new(&startup, settings, Mode::Virtual);
    let mut controls = Controls::new(game, Mode::Virtual, ui);
    controls.focus(true, &NoPointer);
    (controls, startup)
}

fn tick(controls: &mut Controls, scene: &mut GroundScene, now: Instant) -> Work {
    controls.tick_world(0.04, &NoPointer);
    scene.tick(&controls.game.frame().render(), now)
}

// Simulate device revisions and counts only. Check renderer time and deltas independently of individual spawn phase.
fn draw(scene: &mut GroundScene, device: &mut Option<Revision>, v6: bool) -> Result<usize> {
    let seconds = scene.seconds();
    scene.upload(true, |ground, enabled, uploaded_at| {
        assert!(uploaded_at.is_finite() && uploaded_at >= 0.);
        assert_eq!(uploaded_at, seconds);
        assert_eq!(enabled, v6);
        let (kind, _) = ground.ordered().next().unwrap();
        let model = miniatures::ground(kind, enabled).unwrap();
        assert_eq!(model.key == miniatures::Key::Legacy, !v6);
        if !enabled {
            assert_eq!(model.ground_local(seconds), model.ground_local(0.));
        }
        let writes = match ground.changes_since(*device).drops {
            Drops::Keep => 0,
            Drops::Replace => ground.len(),
            Drops::Patch(_) => panic!("Roaming does not evict pages"),
        };
        *device = Some(ground.revision());
        Ok(ItemUploads {
            drops: ground.len(),
            drop_writes: writes,
            drop_batches: 1,
            ..Default::default()
        })
    })?;
    assert!(scene.stats().is_none());
    scene.record(ItemDraws {
        calls: 1,
        drops: 1,
        bags: 0,
    })?;
    Ok(scene.stats().unwrap().0.drop_writes)
}

#[test]
fn demo_reuses_projection_and_keeps_world_motion_behind_pause() -> Result<()> {
    for v6 in [true, false] {
        let (mut controls, startup) = demo(v6);
        let start = Instant::now();
        let mut scene = GroundScene::new(&startup, start);
        let mut device = None;
        let now = start + Duration::from_secs(1);
        assert_eq!(tick(&mut controls, &mut scene, now).built, 1);
        assert!(controls.game.camera().is_some() && scene.projection().published());
        let row = &controls.game.frame().world.ground_items()[0];
        let (key, item) = scene.projection().get(row.id).unwrap();
        assert_eq!(key, row.item_id);
        assert_eq!(item.position, row.position);
        assert_eq!(draw(&mut scene, &mut device, v6)?, 1);

        controls.pause(&NoPointer);
        assert!(controls.ui.menu.visible());
        let skipped = start + Duration::from_millis(1200);
        tick(&mut controls, &mut scene, skipped);
        scene.upload(false, |_, _, _| {
            panic!("Skipped draws must not write to the queue")
        })?;
        assert!(scene.stats().is_none());
        for (ms, seconds) in [(1500, 1.5), (1100, 1.5), (3000, 3.)] {
            let now = start + Duration::from_millis(ms);
            assert_eq!(tick(&mut controls, &mut scene, now).built, 0);
            assert!(scene.stats().is_none() && controls.game.camera().is_some());
            assert_eq!(scene.seconds(), seconds);
            assert_eq!(draw(&mut scene, &mut device, v6)?, 0);
        }
        let _ = controls.game.request_exit();
        tick(&mut controls, &mut scene, start + Duration::from_secs(4));
        assert_eq!(controls.game.frame().flow, Flow::Exited);
        assert!(scene.stats().is_none() && !scene.projection().published());
        assert!(scene.projection().is_empty() && scene.projection().remains().is_empty());
        scene.upload(false, |g, _, seconds| {
            assert_eq!(seconds, 4.);
            assert_eq!(g.changes_since(device).drops, Drops::Replace);
            assert!(g.changes_since(device).replace_remains);
            Ok(ItemUploads::default())
        })?;
        scene.upload(true, |_, _, _| panic!("Cleared twice in one frame"))?;
        scene.record(ItemDraws::default())?;
        assert_eq!(scene.stats().unwrap().1.calls, 0);
    }
    Ok(())
}

#[test]
fn skipped_sessions_and_recreated_device_require_full_handoff() -> Result<()> {
    let (mut controls, startup) = demo(true);
    let start = Instant::now();
    let mut scene = GroundScene::new(&startup, start);
    let mut device = None;
    tick(&mut controls, &mut scene, start + Duration::from_secs(1));
    assert_eq!(draw(&mut scene, &mut device, true)?, 1);
    let first = device;

    let _ = controls.game.disconnect();
    tick(&mut controls, &mut scene, start + Duration::from_secs(2));
    assert!(scene.stats().is_none() && !scene.projection().published());
    assert!(scene.projection().get(1).is_none());
    scene.upload(false, |g, _, seconds| {
        assert_eq!(seconds, 2.);
        assert_eq!(g.changes_since(device).drops, Drops::Replace);
        device = Some(g.revision());
        Ok(ItemUploads::default())
    })?;
    assert!(scene.stats().is_none());
    // Switch worlds again while minimized. Matching IDs and positions must not allow reusing the old device version.
    for n in [3, 4] {
        let _ = controls.game.start(&startup, Launch::Demo)?;
        let now = start + Duration::from_secs(n);
        assert_eq!(tick(&mut controls, &mut scene, now).built, 1);
        scene.upload(false, |_, _, _| {
            panic!("Skipped draws must not enqueue writes")
        })?;
        assert!(scene.record(ItemDraws::default()).is_err());
    }
    assert_eq!(draw(&mut scene, &mut device, true)?, 1);
    assert_ne!(device, first);
    assert_eq!(scene.seconds(), 4.);

    tick(&mut controls, &mut scene, start + Duration::from_secs(5));
    assert_eq!(draw(&mut scene, &mut device, true)?, 0);
    scene.invalidate();
    assert!(scene.stats().is_none());
    device = None;
    assert_eq!(draw(&mut scene, &mut device, true)?, 1);
    assert_eq!(scene.seconds(), 5.);
    assert!(scene.record(ItemDraws::default()).is_err());
    assert!(scene.stats().is_none());

    tick(&mut controls, &mut scene, start + Duration::from_secs(6));
    let failed = scene.upload(true, |_, _, _| {
        anyhow::bail!("Simulated write interruption")
    });
    assert!(failed.is_err());
    assert!(scene.record(ItemDraws::default()).is_err());
    assert!(scene
        .upload(true, |_, _, _| Ok(ItemUploads::default()))
        .is_err());
    assert!(scene.stats().is_none());
    Ok(())
}
