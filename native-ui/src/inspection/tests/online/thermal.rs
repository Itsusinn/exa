//! Hold a real client at the old revision until a conflicting control commits.
use super::*;
use exa_native_client::settings::Mode as Launch;
use std::io::Write;

const NAMES: [&str; 2] = ["north", "south"];

fn display(d: &mut Driver, prefix: &str) {
    d.idle();
    assert_eq!(
        d.complete.iter().filter(|s| s.starts_with(prefix)).count(),
        1,
        "Expected one fully visible thermal label"
    );
}

fn open(d: &mut Driver, start: &Startup, revision: u64, expected: &ThermalSettings) {
    let g = &mut d.game;
    let _ = g.start(start, Launch::Multiplayer).unwrap();
    wait(g, |g| {
        let f = g.frame();
        f.connected
            && f.flow == Flow::World
            && f.world.body.grounded
            && f.world.terrain.equipment.contains_key(&1)
            && f.world.terrain.blocks.len() == 392
    });
    assert_eq!(g.frame().world.calendar.unwrap().0, GameMode::Sandbox);
    assert_eq!(g.capture(), Capture::Free);
    let _ = press(g, input::Button::Left);
    aim(g, [0., 81.5, 16.5]);
    let intent = tap(g, Key::E, false).intent.unwrap();
    assert!(matches!(intent.inventory,Some(Shortcut::Inspect{id:1,revision:r}) if r==revision));
    let _ = g.open_inspection(&intent).unwrap();
    let _ = g.set_ui(ui(Focus::Control));
    let p = g.inspection().unwrap();
    assert_eq!(p.device.kind, Kind::HeatExchanger);
    assert!(p.error.is_empty());
    assert_eq!(p.device.thermal.as_ref(), Some(expected));
    assert_eq!(&p.draft.unwrap().settings, expected);
    assert_eq!(p.feedback, &Feedback::Idle);
    d.idle();
}

fn settle(d: &mut Driver, goal: &ThermalSettings, confirmed: bool) -> u64 {
    let change = model::Change::Thermal(goal.clone());
    assert_eq!(
        d.game.inspection().unwrap().feedback,
        &Feedback::Sent(change.clone())
    );
    wait(&mut d.game, |g| !g.inspection().unwrap().busy());
    let p = d.game.inspection().unwrap();
    let revision = p.device.revision;
    let feedback = if confirmed {
        Feedback::Confirmed(change)
    } else {
        Feedback::Conflict(change)
    };
    assert_eq!(p.feedback, &feedback);
    display(
        d,
        if confirmed {
            "后续修订的目标字段吻合"
        } else {
            "设备已更新，字段冲突"
        },
    );
    revision
}

fn stale(d: &mut Driver, revision: u64, current: &ThermalSettings) {
    let p = d.game.inspection().unwrap();
    assert_eq!(p.device.revision, revision);
    assert_eq!(p.device.thermal.as_ref(), Some(current));
    assert!(p.draft.unwrap().revision < revision && p.apply_thermal().is_none());
    display(d, "设备修订已变化");
    assert!(!d
        .page
        .controls
        .hits
        .iter()
        .any(|(key, _)| matches!(key, Button::Process("应用热控设定", _))));
    d.process("重读当前设置");
    let p = d.game.inspection().unwrap();
    let draft = p.draft.unwrap();
    assert_eq!(draft.revision, revision);
    assert_eq!(&draft.settings, current);
    assert_eq!(p.feedback, &Feedback::Idle);
}

fn race([a, b]: &mut [Driver; 2]) -> u64 {
    let manual = ThermalSettings {
        mode: Mode::Manual,
        duty_fraction: 0.25,
        ..Default::default()
    };
    let competing = ThermalSettings {
        mode: Mode::OutletTemperature,
        target_temperature_k: 340.,
        ..Default::default()
    };
    let final_goal = target();
    a.process("手动换热");
    edit_number(a, "25");
    b.process("目标温度");
    edit_number(b, "340");
    b.idle();
    let old = b.game.inspection().unwrap().apply_thermal().unwrap();
    let queued = b
        .click(&Button::Process("应用热控设定", old.clone()))
        .request
        .unwrap();
    a.process("应用热控设定");
    let first = settle(a, &manual, true);
    assert!(first > 0);
    assert_eq!(b.game.inspection().unwrap().device.revision, 0);
    queued.dispatch(&mut b.page, &mut b.game).unwrap();
    assert_eq!(settle(b, &competing, false), first);
    wait(&mut b.game, |g| {
        g.inspection().unwrap().error == "设备已变化，请重试。"
    });
    display(b, "会话提示　设备已变化，请重试。");
    after_edit(&mut a.game);
    assert!(a.game.inspection().unwrap().error.is_empty());
    assert_eq!(a.game.inspection().unwrap().device.revision, first);
    eprintln!("Only the stale submitter received the revision error");
    assert_eq!(b.game.apply_inspection(old), Err(CommandError::Stale));
    stale(b, first, &manual);
    b.process("目标温度");
    edit_number(b, "350");
    let old = a.game.inspection().unwrap().apply_thermal().unwrap();
    let queued = a
        .click(&Button::Process("应用热控设定", old.clone()))
        .request
        .unwrap();
    after_edit(&mut b.game);
    b.process("应用热控设定");
    let last = settle(b, &final_goal, true);
    assert!(last > first);
    wait(&mut a.game, |g| {
        g.inspection().unwrap().device.revision == last
    });
    assert_eq!(
        queued.dispatch(&mut a.page, &mut a.game),
        Err(CommandError::Stale)
    );
    assert_eq!(a.game.apply_inspection(old), Err(CommandError::Stale));
    stale(a, last, &final_goal);
    for d in [a, b] {
        after_edit(&mut d.game);
        let p = d.game.inspection().unwrap();
        assert_eq!(p.device.revision, last);
        assert!(p.error.is_empty());
        assert_eq!(p.device.thermal.as_ref(), Some(&final_goal));
        display(d, "当前热控　目标温度 350 K");
    }
    eprintln!("Thermal settings: 0 -> {first} manual 25%, conflicting 340 K declined, -> {last} target 350 K");
    last
}

fn target() -> ThermalSettings {
    ThermalSettings {
        mode: Mode::OutletTemperature,
        duty_fraction: 0.25,
        target_temperature_k: 350.,
    }
}

#[test]
#[ignore = "Requires a fresh EXA_THERMAL_PAIR_RUN, EXA_HOST_TEST_DIR, system fonts and exclusive loopback"]
fn conflicting_settings() {
    let value = std::env::var("EXA_THERMAL_PAIR_RUN").unwrap();
    let id = value.parse::<i64>().unwrap();
    assert!(id > 0 && id.to_string() == value);
    let root = Path::new(env!("CARGO_MANIFEST_DIR"))
        .parent()
        .unwrap()
        .join("target");
    let dir = root.join(format!("r10-thermal-pair-{id}"));
    for p in [&root, &dir] {
        assert!(fs::symlink_metadata(p).unwrap().is_dir());
    }
    assert!(fs::read(dir.join("world.bin"))
        .unwrap()
        .starts_with(b"DNG3D001\xdc\x00\x10\x1d"));
    let paths = NAMES.map(|n| dir.join(format!("{n}.uuid")));
    let ids = paths.each_ref().map(|p| fs::read(p).unwrap());
    assert!(ids[0] != ids[1] && ids.iter().all(|v| v.len() == 36));
    fs::File::create_new(dir.join("started")).unwrap();
    let mut clients = paths.each_ref().map(|p| {
        let mut d = Driver::open(&[]);
        assert!(d.game.set_identity_path(p.clone()));
        theme::fonts::install_windows(&d.ctx).unwrap();
        for _ in 0..2 {
            let _ = d.game.menu_presented();
        }
        d
    });
    let mut revision = 0;
    let mut sources = [None; 2];
    for restart in [false, true] {
        crate::pair::session(&dir, NAMES, restart, |starts| {
            let result = std::panic::catch_unwind(std::panic::AssertUnwindSafe(|| {
                let expected = if restart {
                    target()
                } else {
                    ThermalSettings::default()
                };
                for i in if restart { [1, 0] } else { [0, 1] } {
                    let d = &mut clients[i];
                    open(d, &starts[i], revision, &expected);
                    let f = d.game.frame();
                    assert!(f.frontier_source.is_some() && f.frontier_source != sources[i]);
                    sources[i] = f.frontier_source;
                    if restart {
                        display(d, "当前热控　目标温度 350 K");
                    }
                }
                if !restart {
                    revision = race(&mut clients);
                }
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
    write!(
        fs::File::create_new(dir.join("revision")).unwrap(),
        "{revision}"
    )
    .unwrap();
    fs::File::create_new(dir.join("reopened")).unwrap();
}
