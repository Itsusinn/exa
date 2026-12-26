//! Hold a real client at the old revision until a conflicting control commits.
use super::*;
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

fn open(d: &mut Driver, revision: u64, expected: &ThermalSettings) {
    let g = &mut d.game;
    wait(g, |g| g.frame().world.terrain.equipment.contains_key(&1));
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
    let dir = super::paired::directory("EXA_THERMAL_PAIR_RUN", "thermal-pair");
    fs::File::create_new(dir.join("started")).unwrap();
    let mut revision = 0;
    super::paired::paired(&dir, NAMES, |clients, _, restart| {
        let expected = if restart {
            target()
        } else {
            ThermalSettings::default()
        };
        for d in clients.iter_mut() {
            open(d, revision, &expected);
            if restart {
                display(d, "当前热控　目标温度 350 K");
            }
        }
        if !restart {
            revision = race(clients);
        }
    });
    write!(
        fs::File::create_new(dir.join("revision")).unwrap(),
        "{revision}"
    )
    .unwrap();
    fs::File::create_new(dir.join("reopened")).unwrap();
}
