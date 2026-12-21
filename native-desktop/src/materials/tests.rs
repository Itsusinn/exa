use super::*;
use std::time::{Duration, Instant};

const LIMIT: Duration = Duration::from_secs(5);

fn maps(tag: u8) -> Maps {
    Maps {
        color: Default::default(),
        surface: Default::default(),
        granular: vec![vec![tag]],
    }
}

fn queued(result: Result<Maps>) -> Job {
    let (tx, rx) = mpsc::sync_channel(1);
    tx.try_send(result).unwrap();
    Job::from_worker(Ok(rx))
}

fn materials(job: Job) -> Materials {
    Materials {
        options: MaterialOptions::default(),
        job,
    }
}

fn unexpected(_: &Maps, _: MaterialOptions) -> Result<()> {
    panic!("Unexpected upload")
}

#[test]
fn pending_work_does_not_block_or_restart_on_device_change() -> Result<()> {
    let (started, running) = mpsc::sync_channel(1);
    let (release, gate) = mpsc::sync_channel(1);
    let mut app = materials(Job::start(move || {
        started.try_send(thread::current().id())?;
        gate.recv_timeout(LIMIT)?;
        Ok(maps(1))
    }));
    let main = thread::current().id();
    assert_ne!(running.recv_timeout(LIMIT)?, main);
    assert!(!app.prepare(Flow::Home, Mode::Native, unexpected)?);
    app.job.new_device(|| panic!("Restarted before completion"));
    assert!(!app.prepare(Flow::World, Mode::Virtual, unexpected)?);
    release.try_send(())?;
    let limit = Instant::now() + LIMIT;
    while !app.prepare(Flow::World, Mode::Virtual, |data, _| {
        assert_eq!(thread::current().id(), main);
        assert_eq!(data.granular[0], [1]);
        Ok(())
    })? {
        assert!(Instant::now() < limit);
        thread::yield_now();
    }
    assert!(app.prepare(Flow::World, Mode::Virtual, unexpected)?);
    Ok(())
}

#[test]
fn only_replacing_the_device_needs_new_pixels() -> Result<()> {
    let mut app = materials(queued(Ok(maps(1))));
    let mut uploads = Vec::new();
    for device in [1, 2] {
        if device == 2 {
            app.job.new_device(|| queued(Ok(maps(2))));
        }
        use Flow::*;
        assert!(!app.prepare(Stopping, Mode::Native, unexpected)?);
        // Reuse installed textures across home, entry, same-device surface recreation, return and reconnect.
        for flow in [Home, Entering, World, World, Stopping, Home, World] {
            assert!(app.prepare(flow, Mode::Native, |data, _| {
                uploads.push((device, data.granular[0][0]));
                Ok(())
            })?);
        }
    }
    assert_eq!(uploads, [(1, 1), (2, 2)]);
    Ok(())
}

#[test]
fn unavailable_pixels_keep_fallback_but_fail_world_capture() -> Result<()> {
    let (tx, rx) = mpsc::sync_channel(1);
    drop(tx);
    for (job, reason) in [
        (
            Job::from_worker(Err(std::io::Error::other("Creation failed"))),
            "Creation failed",
        ),
        (
            queued(Err(anyhow::anyhow!("Corrupt source"))),
            "Corrupt source",
        ),
        (Job::from_worker(Ok(rx)), "exited early"),
    ] {
        let mut app = materials(job);
        assert!(!app.prepare(Flow::World, Mode::Native, unexpected)?);
        assert!(!app.prepare(Flow::Home, Mode::Virtual, unexpected)?);
        app.job
            .new_device(|| panic!("Automatic retry after generation failure"));
        let error = app
            .prepare(Flow::World, Mode::Virtual, unexpected)
            .unwrap_err();
        assert!(error.to_string().contains(reason));
    }
    Ok(())
}

#[test]
fn upload_error_is_fatal_even_without_capture() {
    let mut app = materials(queued(Ok(maps(3))));
    let error = app
        .prepare(Flow::Home, Mode::Native, |_, _| bail!("Device lost"))
        .unwrap_err();
    assert!(error.to_string().contains("Device lost"));
    assert!(app.prepare(Flow::World, Mode::Native, unexpected).is_err());
}

#[test]
fn exit_drops_receiver_without_waiting_for_worker() -> Result<()> {
    let (release, gate) = mpsc::sync_channel(1);
    let (finished, done) = mpsc::sync_channel(1);
    let app = materials(Job::start(move || {
        gate.recv_timeout(LIMIT)?;
        finished.try_send(())?;
        Ok(maps(4))
    }));
    drop(app);
    release.try_send(())?;
    done.recv_timeout(LIMIT)?;
    Ok(())
}

#[test]
fn surface_switches_are_independent_and_do_not_disable_photos() {
    for v4 in [true, false] {
        for vegetation in [true, false] {
            let settings = options(&Features {
                v4,
                vegetation,
                water: false,
                v5: false,
                v6: false,
                v7: false,
                v9: false,
                v11: false,
            });
            assert_eq!((settings.v4, settings.vegetation), (v4, vegetation));
            assert!(settings.enabled && settings.normals && settings.microdetail);
        }
    }
}

#[test]
fn only_installed_and_drawn_terrain_qualifies() -> Result<()> {
    let mut draws = Draws {
        solid: 12,
        ..Default::default()
    };
    let pending = SurfaceFrame::new(false, &draws);
    assert!(pending.allow_shot(Flow::Home, false)?);
    assert!(!pending.allow_shot(Flow::Entering, false)?);
    assert!(!pending.allow_shot(Flow::Stopping, false)?);
    assert!(!pending.allow_shot(Flow::World, true)?);
    #[cfg(feature = "window-check")]
    assert!(pending.allow_shot(Flow::World, false).is_err());
    #[cfg(not(feature = "window-check"))]
    assert!(!pending.allow_shot(Flow::World, false)?);
    let disabled = SurfaceFrame::new(true, &draws);
    assert!(disabled.allow_shot(Flow::World, true).is_err());
    draws.photo = 12;
    assert!(!SurfaceFrame::new(false, &draws).allow_shot(Flow::World, true)?);
    let drawn = SurfaceFrame::new(true, &draws);
    assert!(drawn.allow_shot(Flow::World, true)?);
    assert!(drawn.allow_shot(Flow::World, false)?);
    draws.solid = 0;
    assert!(!SurfaceFrame::new(true, &draws).allow_shot(Flow::World, true)?);
    assert!(!SurfaceFrame::new(true, &Draws::default()).allow_shot(Flow::World, true)?);
    Ok(())
}

#[test]
fn background_load_delivers_one_complete_embedded_set() -> Result<()> {
    let Job::Pending(rx, _) = Job::start(Maps::load) else {
        bail!("Could not start decoder thread");
    };
    let maps = rx.recv_timeout(Duration::from_secs(30))??;
    let bytes = maps
        .color
        .iter()
        .chain(&maps.surface)
        .chain([&maps.granular])
        .flatten()
        .map(Vec::len)
        .sum::<usize>();
    assert_eq!(bytes, 46_137_332);
    assert!(matches!(
        rx.recv_timeout(LIMIT),
        Err(mpsc::RecvTimeoutError::Disconnected)
    ));
    Ok(())
}
