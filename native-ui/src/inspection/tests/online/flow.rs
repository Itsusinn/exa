//! Exercise live heat exchange through the virtual inspection UI.
use super::*;
use exa_native_client::settings::Mode as Launch;
use exa_protocol::{ControlState, ReadingQuality, ThermalReading};

fn find(g: &Controller, origin: [i32; 3]) -> &Equipment {
    g.frame()
        .world
        .terrain
        .equipment
        .values()
        .find(|d| d.origin == origin)
        .unwrap()
}

fn reading(g: &Controller) -> Option<&ThermalReading> {
    Instruments::read(find(g, [0, 81, 16])).thermal
}

fn visible(d: &Driver, label: &str) {
    assert_eq!(
        d.complete.iter().filter(|s| s.as_str() == label).count(),
        1,
        "Missing or duplicate complete label: {label}"
    );
}

fn open(d: &mut Driver, kind: Kind, origin: [i32; 3]) {
    let (feet, point) = match kind {
        Kind::HeatExchanger => ([0.5, 81., 13.5], [1., 81.5, 17.5]),
        Kind::Vessel => ([-5., 81., 25.5], [-5., 82.4, 23.]),
        Kind::Pump => (
            [-1.5, 81., if origin[2] == 16 { 13.5 } else { 21.5 }],
            [-1.5, 81.5, origin[2] as f32 + 0.5],
        ),
        _ => unreachable!(),
    };
    let g = &mut d.game;
    let [x, y, z] = feet;
    thread::sleep(Duration::from_millis(600));
    let command = Command::Chat(format!("/tp {x} {y} {z}"));
    assert_eq!(g.dispatch(g.frame().scope, command).dispatch, Some(Ok(())));
    wait(g, |g| {
        let f = g.frame();
        f.world.body.grounded
            && f.world
                .body
                .position
                .into_iter()
                .zip(feet)
                .all(|(a, b)| (a - b).abs() < 0.1)
            && f.world.terrain.blocks.len() == 392
            && f.world.terrain.equipment.len() == 12
            && reading(g).is_some()
    });
    let expected = find(g, origin);
    assert_eq!(expected.kind, kind);
    let (id, revision) = (expected.id, expected.revision);
    assert_eq!(g.capture(), Capture::Free);
    let _ = press(g, input::Button::Left);
    assert_eq!(g.capture(), Capture::Captured);
    aim(g, point);
    let intent = tap(g, Key::E, false).intent.unwrap();
    assert!(
        matches!(intent.inventory,Some(Shortcut::Inspect{id:i,revision:r}) if (i,r)==(id,revision))
    );
    let _ = g.open_inspection(&intent).unwrap();
    let _ = g.set_ui(ui(Focus::Control));
    let p = g.inspection().unwrap();
    assert_eq!(p.device.id, id);
    assert!(p.error.is_empty());
    if kind == Kind::HeatExchanger {
        let ports = p.ports().map(|p| p.circuit).collect::<Vec<_>>();
        assert_eq!(ports.len(), 4);
        for c in [0, 1] {
            assert_eq!(ports.iter().filter(|v| **v == c).count(), 2);
        }
    }
    eprintln!("Opened device {id} revision {revision} at {origin:?}");
    d.idle();
}

fn close(d: &mut Driver) {
    let out = d.key(Key::Escape, false, egui::Key::Escape);
    let _ = d.page.set_ui(&mut d.game, out.ui.unwrap());
    assert!(d.game.inspection().is_none());
}

fn submit(d: &mut Driver, label: &str, change: model::Change) {
    let revision = d.game.inspection().unwrap().device.revision;
    d.process(label);
    let p = d.game.inspection().unwrap();
    assert_eq!(p.feedback, &Feedback::Sent(change.clone()));
    assert!(p.busy() && p.apply_thermal().is_none() && p.reload_thermal().is_none());
    d.idle();
    assert!(!d
        .page
        .controls
        .hits
        .iter()
        .any(|h| matches!(h.0, Button::Process("应用热控设定" | "重读当前设置", _))));
    wait(&mut d.game, |g| !g.inspection().unwrap().busy());
    let p = d.game.inspection().unwrap();
    assert_eq!(p.feedback, &Feedback::Confirmed(change));
    assert!(p.device.revision > revision && p.error.is_empty());
    eprintln!(
        "Confirmed device {} revision {revision} -> {}",
        p.device.id, p.device.revision
    );
    after_edit(&mut d.game);
}

fn pump(d: &mut Driver, z: i32, enabled: bool) {
    open(d, Kind::Pump, [-2, 81, z]);
    assert_ne!(d.game.inspection().unwrap().device.enabled, enabled);
    submit(
        d,
        if enabled { "启动泵" } else { "停止泵" },
        model::Change::Pump(enabled),
    );
    assert_eq!(d.game.inspection().unwrap().device.enabled, enabled);
    close(d);
}

fn settings(mode: Mode) -> ThermalSettings {
    ThermalSettings {
        mode,
        duty_fraction: 0.7,
        target_temperature_k: 340.,
    }
}

fn draft(d: &mut Driver, flowing: bool) {
    let authority = d.game.inspection().unwrap().device.thermal.clone().unwrap();
    if authority.mode != Mode::Manual {
        d.process("手动换热");
    }
    edit_number(d, "42");
    d.process("目标温度");
    edit_number(d, "333.3");
    let sample = reading(&d.game).unwrap().sampled_at_tick;
    let start = d.game.frame().world.online().unwrap().tick().unwrap();
    let end = Instant::now() + Duration::from_secs(6);
    loop {
        let _ = d.game.tick(0.);
        d.idle();
        let p = d.game.inspection().unwrap();
        let s = &p.draft.unwrap().settings;
        assert_eq!(s.duty_fraction, 0.42);
        assert_eq!(s.target_temperature_k, 333.3);
        assert_eq!(p.device.thermal.as_ref(), Some(&authority));
        visible(d, "热控草稿　目标温度 333.3 K");
        let now = d.game.frame().world.online().unwrap().tick().unwrap();
        let tick = reading(&d.game).unwrap().sampled_at_tick;
        if now >= start + 21 && (!flowing || tick > sample) {
            eprintln!(
                "Draft retained for {} ticks, sample {sample} -> {tick}",
                now - start
            );
            break;
        }
        assert!(Instant::now() < end, "Missing thermal sample");
        thread::sleep(Duration::from_millis(15));
    }
    d.process("重读当前设置");
    assert_eq!(
        d.game.inspection().unwrap().draft.unwrap().settings,
        authority
    );
}

fn streams(d: &mut Driver, manual: bool) {
    wait(&mut d.game, |g| {
        reading(g).is_some_and(|t| {
            t.quality == ReadingQuality::Available
                && t.heat_w.abs() > 1.
                && t.flow_m3_s.iter().all(|q| q.abs() > 1e-9)
                && if manual {
                    t.control_state == ControlState::Manual
                } else {
                    matches!(
                        t.control_state,
                        ControlState::Regulating | ControlState::Limited
                    )
                }
        })
    });
    d.idle();
    let t = reading(&d.game).unwrap();
    visible(d, "双流道独立计量");
    if manual {
        visible(d, "当前热控　手动 70%");
    } else {
        visible(d, "当前热控　目标温度 340 K");
        visible(
            d,
            if t.control_state == ControlState::Regulating {
                "温度调节中"
            } else {
                "热控受限，未达到目标"
            },
        );
    }
    for (i, name) in ["A 侧", "B 侧"].into_iter().enumerate() {
        let inlet = t.inlet_temperature_k[i].unwrap();
        let outlet = t.outlet_temperature_k[i].unwrap();
        assert!(if i == 0 {
            inlet > outlet
        } else {
            inlet < outlet
        });
        let rate = readings::flow(Some(t.flow_m3_s[i]));
        visible(
            d,
            &format!("{name}　{rate}　入口 {inlet:.3} K → 出口 {outlet:.3} K"),
        );
    }
    eprintln!(
        "Operating state {:?}, heat {} W, rates {:?} m3/s",
        t.control_state, t.heat_w, t.flow_m3_s
    );
}

fn vessel(d: &mut Driver) {
    open(d, Kind::Vessel, [-6, 81, 22]);
    wait(&mut d.game, |g| {
        g.inspection()
            .unwrap()
            .instruments()
            .thermal
            .is_some_and(|t| t.quality == ReadingQuality::Available)
    });
    d.idle();
    let t = d
        .game
        .inspection()
        .unwrap()
        .instruments()
        .thermal
        .unwrap()
        .clone();
    let fraction = t.vapor_fraction.unwrap();
    assert!(fraction > 0. && fraction < 1.);
    visible(d, &format!("气相摩尔分率　{:.3} %", fraction * 100.));
    let _ = d.click(&Button::Details);
    assert!(d.page.details);
    for _ in 0..4 {
        d.idle();
    }
    let _ = d.key(Key::PageDown, false, egui::Key::PageDown);
    for _ in 0..48 {
        d.idle();
    }
    for (i, name) in ["正丁烷", "正戊烷"].into_iter().enumerate() {
        let liquid = t.liquid_moles[i];
        let gas = t.vapor_moles[i];
        assert!(liquid > 0. && gas > 0. && (liquid + gas - 1000.).abs() < 1e-5);
        visible(
            d,
            &format!("{name}　液相 {liquid:.3} mol　气相 {gas:.3} mol"),
        );
    }
    eprintln!("Two phases: vapor fraction {fraction}, 1000 mol per component");
    close(d);
}

fn exercise(d: &mut Driver) {
    open(d, Kind::HeatExchanger, [0, 81, 16]);
    assert_eq!(reading(&d.game).unwrap().quality, ReadingQuality::NoFlow);
    draft(d, false);
    d.process("手动换热");
    edit_number(d, "70");
    submit(
        d,
        "应用热控设定",
        model::Change::Thermal(settings(Mode::Manual)),
    );
    close(d);
    for z in [16, 18] {
        pump(d, z, true);
    }
    open(d, Kind::HeatExchanger, [0, 81, 16]);
    streams(d, true);
    draft(d, true);
    d.process("目标温度");
    edit_number(d, "340");
    submit(
        d,
        "应用热控设定",
        model::Change::Thermal(settings(Mode::OutletTemperature)),
    );
    streams(d, false);
    close(d);
    vessel(d);
    for z in [16, 18] {
        pump(d, z, false);
    }
}

fn stopped(d: &mut Driver) -> [u64; 3] {
    open(d, Kind::HeatExchanger, [0, 81, 16]);
    wait(&mut d.game, |g| {
        reading(g).is_some_and(|t| {
            t.quality == ReadingQuality::NoFlow
                && t.heat_w.abs() < 1e-9
                && t.flow_m3_s.iter().all(|q| q.abs() < 1e-9)
        })
    });
    for z in [16, 18] {
        assert!(!find(&d.game, [-2, 81, z]).enabled);
    }
    d.idle();
    visible(d, "当前热控　目标温度 340 K");
    visible(d, "换热流量不足，分侧查看实测值。");
    let p = d.game.inspection().unwrap();
    assert_eq!(p.device.thermal, Some(settings(Mode::OutletTemperature)));
    let revisions = [
        p.device.revision,
        find(&d.game, [-2, 81, 16]).revision,
        find(&d.game, [-2, 81, 18]).revision,
    ];
    close(d);
    revisions
}

#[test]
#[ignore = "Requires a fresh thermal_flow::prepare run, system fonts and exclusive loopback"]
fn heat_exchange() {
    let value = std::env::var("EXA_THERMAL_FLOW_RUN").unwrap();
    let id = value.parse::<i64>().unwrap();
    assert!(id > 0 && id.to_string() == value);
    let target = Path::new(env!("CARGO_MANIFEST_DIR"))
        .parent()
        .unwrap()
        .join("target");
    let dir = target.join(format!("r10-thermal-flow-{id}"));
    let live = dir.join("live");
    for p in [&target, &dir, &live] {
        assert!(p.symlink_metadata().unwrap().is_dir());
    }
    assert!(dir.join("ready").symlink_metadata().unwrap().is_file());
    let save = live.join("world3d.bin");
    assert!(
        save.symlink_metadata().unwrap().is_file()
            && fs::read(&save)
                .unwrap()
                .starts_with(b"DNG3D001\xdc\x00\x10\x1d")
    );
    fs::File::create_new(dir.join("started")).unwrap();
    let identity = live.join("operator.uuid");
    assert!(!identity.try_exists().unwrap());
    let start = Startup::resolve([] as [&str; 0], &live, Some(&live), |k| {
        (k == "EXA_SAVE_PATH").then(|| save.clone().into_os_string())
    })
    .unwrap();
    let mut d = Driver::open(&[]);
    assert!(d.game.set_identity_path(identity.clone()));
    theme::fonts::install_windows(&d.ctx).unwrap();
    for _ in 0..2 {
        let _ = d.game.menu_presented();
    }
    let mut previous = None;
    let mut receipt = None;
    for restart in [false, true] {
        let _ = d.game.start(&start, Launch::Sandbox).unwrap();
        let result = std::panic::catch_unwind(std::panic::AssertUnwindSafe(|| {
            wait(&mut d.game, |g| {
                let f = g.frame();
                f.flow == Flow::World && f.local_running && f.connected && f.world.body.grounded
            });
            let f = d.game.frame();
            assert_eq!(f.world.calendar.unwrap().0, GameMode::Sandbox);
            assert!(f.frontier_source.is_some() && f.frontier_source != previous);
            previous = f.frontier_source;
            if !restart {
                exercise(&mut d);
            }
            let revision = stopped(&mut d);
            if restart {
                vessel(&mut d);
            }
            let bytes = fs::read(&identity).unwrap();
            assert!(bytes.len() == 37 && bytes.ends_with(b"\n"));
            if let Some((old, first)) = &receipt {
                assert!(*old == revision && first == &bytes);
            } else {
                receipt = Some((revision, bytes));
            }
        }));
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
            assert!(!f.local_error && Instant::now() < end);
            if !f.connected
                && !f.local_running
                && !f.shutdown_pending
                && f.flow == if exit { Flow::Exited } else { Flow::Home }
            {
                break;
            }
            thread::sleep(Duration::from_millis(10));
        }
        assert!(d.game.inspection().is_none());
        let _locks = ["world3d.bin.lock", "operator.uuid.lock"].map(|name| {
            let file = fs::File::open(live.join(name)).unwrap();
            assert_eq!(file.metadata().unwrap().len(), 0);
            file.try_lock().unwrap();
            file
        });
        eprintln!("Clean shutdown after restart={restart}, both locks available");
        if let Err(error) = result {
            std::panic::resume_unwind(error);
        }
    }
    use std::io::Write;
    let ([hx, a, b], _) = receipt.unwrap();
    writeln!(
        fs::File::create_new(dir.join("reopened")).unwrap(),
        "{hx} {a} {b}"
    )
    .unwrap();
}
