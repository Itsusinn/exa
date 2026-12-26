//! Run two independent peers and reconnect in reverse order after a clean shutdown.
use super::*;
use exa_client_runtime::settings::Mode as Launch;
pub(super) fn directory(variable: &str, name: &str) -> PathBuf {
    let value = std::env::var(variable).unwrap();
    let id = value.parse::<i64>().unwrap();
    assert!(id > 0 && id.to_string() == value);
    let root = Path::new(env!("CARGO_MANIFEST_DIR"))
        .parent()
        .unwrap()
        .parent()
        .unwrap()
        .join("target");
    let dir = root.join(format!("r10-{name}-{id}"));
    for p in [&root, &dir] {
        assert!(fs::symlink_metadata(p).unwrap().is_dir());
    }
    dir
}

pub(super) fn paired(
    dir: &Path,
    names: [&str; 2],
    mut exercise: impl FnMut(&mut [Driver; 2], &[Startup; 2], bool),
) {
    assert!(dir.symlink_metadata().unwrap().is_dir());
    for file in [
        "world.bin".to_owned(),
        format!("{}.uuid", names[0]),
        format!("{}.uuid", names[1]),
    ] {
        assert!(dir.join(file).symlink_metadata().unwrap().is_file());
    }
    assert!(fs::read(dir.join("world.bin"))
        .unwrap()
        .starts_with(b"DNG3D001\xdc\x00\x10\x1d"));
    let paths = names.map(|n| dir.join(format!("{n}.uuid")));
    let ids = paths.each_ref().map(|p| fs::read(p).unwrap());
    assert!(ids[0] != ids[1] && ids.iter().all(|v| v.len() == 36));

    let mut clients = paths.each_ref().map(|p| {
        let mut d = Driver::open(&[]);
        assert!(d.game.set_identity_path(p.clone()));
        theme::fonts::install_for_test(&d.ctx).unwrap();
        for _ in 0..2 {
            let _ = d.game.menu_presented();
        }
        d
    });

    let mut sources = [None; 2];
    for restart in [false, true] {
        crate::pair::session(dir, names, restart, |starts| {
            let result = std::panic::catch_unwind(std::panic::AssertUnwindSafe(|| {
                for i in if restart { [1, 0] } else { [0, 1] } {
                    let d = &mut clients[i];
                    let start = &starts[i];
                    let g = &mut d.game;
                    let _ = g.start(start, Launch::Multiplayer).unwrap();
                    wait(g, |g| {
                        let f = g.frame();
                        f.connected
                            && f.flow == Flow::World
                            && f.world.body.grounded
                            && f.world.terrain.blocks.len() == 392
                    });
                    assert_eq!(g.frame().world.calendar.unwrap().0, GameMode::Sandbox);
                    assert_eq!(g.capture(), Capture::Free);

                    let f = d.game.frame();
                    assert!(f.frontier_source.is_some() && f.frontier_source != sources[i]);
                    sources[i] = f.frontier_source;
                }
                exercise(&mut clients, starts, restart);
            }));
            for d in &mut clients {
                let exit = restart || result.is_err();
                let _ = if exit {
                    d.game.request_exit()
                } else {
                    d.game.disconnect()
                };
                let end = Instant::now() + Duration::from_secs(45);
                loop {
                    let _ = d.game.tick(0.);
                    let f = d.game.frame();
                    assert!(Instant::now() < end && !f.local_error);
                    if !f.connected
                        && !f.shutdown_pending
                        && f.flow == if exit { Flow::Exited } else { Flow::Home }
                    {
                        break;
                    }
                    thread::sleep(Duration::from_millis(5));
                }
                assert!(d.game.inspection().is_none());
                d.page = Inspection::default();
            }
            if let Err(error) = result {
                std::panic::resume_unwind(error);
            }
        });
        assert!(paths.each_ref().map(|p| fs::read(p).unwrap()) == ids);
    }
}

pub(super) fn operators(
    variable: &str,
    name: &str,
    mut exercise: impl FnMut(
        &mut [Driver; 2],
        &exa_client_runtime::settings::Paths,
        bool,
    ) -> [(u64, u64); 3],
) {
    use std::io::Write;
    let root = directory(variable, name);
    assert!(root.join("ready").symlink_metadata().unwrap().is_file());
    fs::File::create_new(root.join("started")).unwrap();
    let mut first = None;
    paired(
        &root.join("live"),
        ["inspector", "mechanic"],
        |clients, starts, restart| {
            let current = exercise(clients, &starts[0].paths, restart);
            if restart {
                assert_eq!(first, Some(current));
            } else {
                first = Some(current);
            }
        },
    );
    let [first, second, third] = first.unwrap().map(|v| v.1);
    writeln!(
        fs::File::create_new(root.join("reopened")).unwrap(),
        "{first} {second} {third}"
    )
    .unwrap();
}
