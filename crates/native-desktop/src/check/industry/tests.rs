//! CPU negative cases. Stop real menu clicks before Controller launch without connecting or creating a GPU.
use super::{authority::Device, input::permitted, route::site, *};
use crate::{check::menu, ui::Status};
use exa_desktop::Scene;
use exa_native_client::{
    input::{Capture, Key, Panel},
    settings::Mode as Launch,
    Controller,
};
use exa_native_ui::Action;
use std::{
    fs,
    path::PathBuf,
    time::{SystemTime, UNIX_EPOCH},
};

fn isolated() -> Result<PathBuf> {
    let stamp = SystemTime::now().duration_since(UNIX_EPOCH)?.as_nanos();
    let root = Path::new(env!("CARGO_MANIFEST_DIR"))
        .join("../../target")
        .join(format!("m8h1-menu-{}-{stamp}", std::process::id()));
    fs::create_dir(&root)?;
    Ok(root)
}

#[test]
fn require_separate_percentage_volume_and_pressure_on_same_tank() {
    let readings = json!({"liquid_m3":[0.,24.125],"pressure_pa":101000.});
    let mut drawing = Drawing {
        rows: vec![
            json!([3, "Tag", "TK  常压罐  #3"]),
            json!([3, "Quantity", "液量  0.0%"]),
            json!([3, "Volume", "0.000 / 24.125 m³"]),
            json!([3, "Pressure", "绝压  101.00 kPa"]),
            json!([3, "Range", "显示 0–200 kPa"]),
        ],
        ..Drawing::default()
    };
    assert!(drawing.matches_tank(3, &readings));
    assert!(!drawing.matches_tank(4, &readings));
    for index in 0..5 {
        let row = drawing.rows.remove(index);
        assert!(!drawing.matches_tank(3, &readings));
        drawing.rows.insert(index, row);
    }
    drawing.rows[1][1] = json!("Volume");
    drawing.rows[2][1] = json!("Quantity");
    assert!(!drawing.matches_tank(3, &readings));
    drawing.rows.remove(2);
    drawing.rows[1] = json!([3, "Quantity", "液量  0.000 / 24.125 m³"]);
    assert!(!drawing.matches_tank(3, &readings));
}

#[test]
fn aim_uses_actual_eye_wraps_yaw_and_limits_pitch() -> Result<()> {
    use exa_native_client::{controller::Camera, input::View};
    let mut camera = Camera {
        eye: [-12.5, 72.125, 21.],
        view: View {
            yaw: 5.75,
            pitch: -0.32,
        },
        fov_degrees: 80.,
    };
    let point = [-12.51, 67., 21.];
    let [dx, dy] = input::motion(camera, point, 1.)?;
    assert!((5.75 + dx * 0.0025 + std::f64::consts::FRAC_PI_2).abs() < 1e-5);
    assert!(-0.32 - dy * 0.0025 < -1.45);
    assert!(!input::aimed(camera, point));
    camera.view.yaw = 1.5 * std::f32::consts::PI;
    camera.view.pitch = -1.45;
    assert!(input::aimed(camera, point));
    assert!(input::motion(camera, camera.eye, 1.).is_err());
    assert!(input::motion(camera, point, 1.2).is_err());
    assert!(input::motion(camera, [f32::NAN; 3], 1.).is_err());
    camera.view.yaw = f32::INFINITY;
    assert!(input::motion(camera, point, 1.).is_err());
    Ok(())
}

#[test]
fn production_menu_stops_before_sandbox_launch() -> Result<()> {
    for dpi in [1., 1.25] {
        let dir = isolated()?;
        let start = menu::startup(&dir)?;
        ensure!(start.paths.world(false) == dir.join("world3d.bin"));
        let (mut game, file) = Controller::open(&start, Mode::Virtual)?;
        ensure!(game.set_identity_path(dir.join("client.uuid")));
        let mut ui = Status::new(&start, file, Mode::Virtual);
        ui.install_for_layout_test();
        let mut c = Controls::new(game, Mode::Virtual, ui);
        let mut keys = Keys::default();
        let mut route = Route::default();
        let frame = Presented {
            size: [1280, 800],
            flow: Flow::Home,
            saved: false,
            solid: 0,
            scene: Scene::default(),
            landscape_seconds: None,
            rgba_sha256: None,
        };
        let mut clicks = vec![];
        let mut intercepted = false;
        for _ in 0..24 {
            let panel = c.ui.check_panel();
            let mut out = c.ui.run(&c.game.frame(), frame.size, dpi);
            out.full.textures_delta.clear();
            let layout = Layout::inspect(&out, panel, false, true);
            let action = route.action(&start, out.action.as_ref(), "None", panel)?;
            if out.action.is_some() {
                ensure!(
                    action == "StartSandbox" && clicks == ["单人游戏", "沙盒世界"],
                    "Sandbox entry click sequence mismatch"
                );
                intercepted = true;
                break;
            }
            ensure!(!c.finish_ui(out, true, None, &NoPointer));
            if let Some(batch) = route.advance(Page {
                frame: &frame,
                layout: &layout,
                drawing: &Drawing::default(),
                surface_ready: false,
                after: c.ui.check_panel(),
                after_consumes: c.ui.consumes(),
                capture: c.game.capture(),
                sample: None,
            })? {
                if let input::Batch::Down(label, _) = batch {
                    clicks.push(label);
                }
                batch.send(&mut c, &mut keys, dpi)?;
            }
        }
        ensure!(intercepted && !c.game.frame().local_running && !c.game.frame().connected);
        ensure!(fs::read_dir(dir)?.count() == 0);
    }
    Ok(())
}

#[test]
fn reject_unrequested_actions_and_path_substitution() -> Result<()> {
    let start = menu::startup(&isolated()?)?;
    let mut route = Route::default();
    let mut expected = start.clone();
    expected.launch.mode = Launch::Sandbox;
    let launch = |s| Action::Start(Box::new(s));
    let check =
        |r: &Route, action: Action| r.action(&start, Some(&action), "None", Panel::SinglePlayer);
    assert!(check(&route, launch(expected.clone())).is_err());
    route.stage = Stage::Enter;
    route.click = Some(Click::Up("沙盒世界"));
    assert!(check(&route, launch(expected.clone())).is_ok());
    for mode in [
        Launch::Demo,
        Launch::Multiplayer,
        Launch::Survival,
        Launch::Menu,
    ] {
        let mut wrong = expected.clone();
        wrong.launch.mode = mode;
        assert!(check(&route, launch(wrong)).is_err());
    }
    expected.paths.save_override = None;
    assert!(check(&route, launch(expected)).is_err());
    assert!(check(&route, Action::RequestExit).is_err());
    route.click = Some(Click::Up("保存设计"));
    assert!(route.action(&start, None, "Design", Panel::Design).is_err());
    route.stage = Stage::Saved;
    assert!(route.action(&start, None, "Design", Panel::Design).is_ok());
    assert!(route
        .action(&start, None, "Design", Panel::Inspection)
        .is_err());
    route.click = None;
    for request in ["Build", "Design", "Inspection", "Hud", "Items"] {
        assert!(route.action(&start, None, request, Panel::None).is_err());
    }
    Ok(())
}

#[test]
fn reject_stale_or_unarmed_readback_and_unready_surface() {
    let mut route = Route::default();
    let mut frame = Presented {
        size: [1280, 800],
        flow: Flow::World,
        saved: true,
        solid: 1,
        scene: Scene {
            columns: 49,
            current: 392,
            pending: 0,
        },
        landscape_seconds: None,
        rgba_sha256: None,
    };
    let sample = Sample {
        ack: 1,
        tick: 8,
        ..Sample::default()
    };
    let check = |r: &mut Route, f: &Presented, ready| {
        r.advance(Page {
            frame: f,
            layout: &Layout::default(),
            drawing: &Drawing::default(),
            surface_ready: ready,
            after: Panel::None,
            after_consumes: false,
            capture: Capture::Free,
            sample: Some(sample.clone()),
        })
    };
    route.stage = Stage::Enter;
    assert!(check(&mut route, &frame, true).is_err());
    route.shot = Some("hud.png");
    assert!(check(&mut route, &frame, false).is_err());
    route.stage = Stage::Control;
    let mut stale = sample.clone();
    stale.tick += 1;
    route.live = Some(stale);
    frame.saved = false;
    assert!(check(&mut route, &frame, true).is_err());
}

#[test]
fn release_waits_for_the_first_unblocked_layout_after_escape_or_apply() -> Result<()> {
    use Stage::*;
    let frame = Presented {
        size: [1280, 800],
        flow: Flow::World,
        saved: false,
        solid: 1,
        scene: Scene::default(),
        landscape_seconds: None,
        rgba_sha256: None,
    };
    let step = |r: &mut Route, layout: &Layout, after, capture, after_consumes| {
        r.advance(Page {
            frame: &frame,
            layout,
            drawing: &Drawing::default(),
            surface_ready: true,
            after,
            after_consumes,
            capture,
            sample: None,
        })
    };
    let free = Capture::Free;
    let blocked = Layout::free_view(true);
    let ready = Layout::free_view(false);
    for (stage, panel, next) in [
        (CaptureTank, Panel::Journal, Select(0)),
        (CaptureBuild, Panel::Build, Search(0)),
        (CapturePump, Panel::Inspection, Select(1)),
        (CaptureDesign, Panel::Inspection, Design),
        (CaptureTower, Panel::Design, Select(2)),
        (CapturePause, Panel::Build, Background),
    ] {
        let mut route = Route::default();
        route.stage = stage;
        let mut old = Layout::default();
        old.panel = panel;
        if stage == CaptureBuild {
            route.click = Some(Click::Up("应用并预览"));
        }
        assert!(step(&mut route, &old, Panel::None, free, true)?.is_none());
        for consumes in [true, false] {
            assert!(step(&mut route, &blocked, Panel::None, free, consumes)?.is_none());
            assert_eq!(route.stage, stage);
            assert!(route.click.is_none() && route.shot.is_none());
        }
        assert!(step(&mut route, &blocked, panel, free, false).is_err());
        assert!(step(&mut route, &blocked, Panel::None, Capture::Captured, false).is_err());
        assert!(step(&mut route, &ready, Panel::None, free, true).is_err());
        assert!(step(&mut route, &Layout::default(), Panel::None, free, false).is_err());
        assert!(
            matches!(
                step(&mut route, &ready, Panel::None, free, false)?,
                Some(input::Batch::Hover("视角", [640., 400.]))
            ),
            "Missing center hover on the first free frame"
        );
        assert_eq!(route.stage, next);
        assert!(step(&mut route, &blocked, Panel::None, free, false).is_err());
    }
    Ok(())
}

#[test]
fn reject_unfocused_controls_bad_sites_and_offscreen_labels() {
    assert!(permitted(Key::B, Panel::None, Capture::Captured));
    assert!(!permitted(Key::B, Panel::None, Capture::Free));
    assert!(!permitted(Key::Digit(0), Panel::None, Capture::Captured));
    assert!(!permitted(Key::E, Panel::Journal, Capture::Free));
    assert!(!permitted(Key::Enter, Panel::Home, Capture::Free));
    assert!(
        Layout::default().pixel("沙盒世界").is_err(),
        "Resolved a missing sandbox control"
    );
    let eye = [-0.5, 65.58, -0.5];
    assert!(site(0, eye, [-3, 64, 1]));
    assert!(!site(0, eye, [-3, 64, -4]));
    assert!(!site(0, eye, [-3, 67, 1]));
    assert!(!site(1, eye, [0, 64, 2]));
    let mut drawing = Drawing {
        glyphs: 22,
        labels: 5,
        bounds: Some([-1., 200., 120., 320.]),
        ..Drawing::default()
    };
    assert!(!drawing.readable());
    drawing.bounds = Some([10., 200., 120., 320.]);
    assert!(drawing.readable());
    drawing.glyphs = 0;
    assert!(!drawing.readable());
}

#[test]
fn require_revised_same_pump_and_fresh_source_on_reopen() -> Result<()> {
    let pump = Device {
        id: 2,
        revision: 4,
        origin: [-3, 40, 1],
        size: None,
        running: false,
    };
    let on = Device {
        revision: 5,
        running: true,
        ..pump
    };
    assert!(on.started(pump));
    assert!(!Device { id: 3, ..on }.started(pump));
    assert!(!Device { revision: 4, ..on }.started(pump));
    let first = Sample {
        generation: 1,
        source: 1,
        tick: 120,
        ack: 12,
        counts: [1; 3],
        tank: Some(Device {
            id: 1,
            size: Some([3, 4]),
            ..pump
        }),
        pump: Some(on),
        ..Sample::default()
    };
    let mut after = first.clone();
    after.generation += 1;
    assert!(after.reopened(&first).is_err());
    after.source += 1;
    after.reopened(&first)?;
    assert!(after.follows(&first).is_err());
    after.pump = Some(pump);
    assert!(after.reopened(&first).is_err());
    after.pump = Some(on);
    after.tank.as_mut().unwrap().size = Some([2, 3]);
    assert!(after.reopened(&first).is_err());
    Ok(())
}

mod online;

#[test]
fn rays_are_bounded_and_only_the_current_preview_can_pass() {
    let p = [-0.5, 64.002, -0.5];
    assert_eq!(route::candidate(0, false, p, 0), Some([0.5, 64., 2.5]));
    assert_eq!(route::candidate(0, false, p, 10), Some([0.5, 63., 2.5]));
    for (i, blocked, n) in [(0, true, 6), (0, false, 50), (1, false, 40)] {
        assert!(route::candidate(i, blocked, p, n - 1).is_some());
        assert!(route::candidate(i, blocked, p, n).is_none());
    }
    let mut s = Sample {
        eye: [-0.5, 65.582, -0.5],
        ..Default::default()
    };
    assert_eq!(route::accepted(&s, 0, false), None);
    let origin = [-3, 65, 1];
    s.preview = Some((origin, true));
    assert_eq!(route::accepted(&s, 0, false), None);
    s.preview = Some((origin, false));
    assert_eq!(route::accepted(&s, 0, true), None);
    assert_eq!(route::accepted(&s, 0, false), Some(origin));
    assert!(!site(0, s.eye, [-3, 64, 3]));
    assert!(!site(0, s.eye, [-1, 64, 1]));
    assert!(!site(1, s.eye, [-1, 61, -2]));
}

#[test]
fn placement_waits_for_anchor_refresh_without_repeating_input() -> Result<()> {
    for i in 0..2 {
        placement(i, None)?;
        for fault in [
            "columns",
            "sections",
            "surface",
            "entities",
            "ack",
            "origin",
            "inventory",
            "source",
            "capture",
            "panel",
            "readback",
        ] {
            placement(i, Some(fault))?;
        }
    }
    Ok(())
}

fn placement(i: usize, fault: Option<&str>) -> Result<()> {
    use input::Batch;
    let tank = Device {
        id: 1,
        revision: 1,
        origin: [-3, 65, 1],
        size: Some([3, 4]),
        running: false,
    };
    let pump = Device {
        id: 2,
        origin: [-1, 65, -2],
        size: None,
        ..tank
    };
    let meter = [-1., 66., 1.];
    let layout = Layout::default();
    let dev = [tank, pump][i];
    let mut frame = Presented {
        size: [1280, 800],
        flow: Flow::World,
        saved: false,
        solid: 1,
        scene: Scene {
            columns: 49,
            current: 392,
            pending: 0,
        },
        landscape_seconds: None,
        rgba_sha256: None,
    };
    let mut drawing = Drawing {
        preview: 1,
        devices: i,
        ..Default::default()
    };
    let mut sample = Sample {
        eye: [-0.5, 65.582, -0.5],
        tick: 10,
        ack: 1,
        inventory: 1 + i as u64,
        counts: if i == 0 { [2, 2, 1] } else { [1, 2, 1] },
        slots: [Some(0), Some(2), Some(7)],
        selected: Some(authority::ITEMS[i]),
        size: dev.size,
        preview: Some((dev.origin, false)),
        tank: (i == 1).then_some(tank),
        ..Default::default()
    };
    let step = |r: &mut Route, f: &Presented, d: &Drawing, s: &Sample, surface_ready| {
        r.advance(Page {
            frame: f,
            layout: &layout,
            drawing: d,
            surface_ready,
            after: Panel::None,
            after_consumes: false,
            capture: Capture::Captured,
            sample: Some(s.clone()),
        })
    };
    let mut r = Route::default();
    r.stage = Stage::Search(i);
    r.saved = 3 + i;
    r.live = Some(sample.clone());
    if i == 0 {
        assert!(step(&mut r, &frame, &drawing, &sample, true)?.is_none());
        assert_eq!(r.shot, Some("valid.png"));
        frame.saved = true;
    }
    assert!(matches!(
        step(&mut r, &frame, &drawing, &sample, true)?,
        Some(Batch::Place)
    ));
    frame.saved = false;
    sample.tick += 7;
    sample.inventory += 1;
    sample.counts[i] -= 1;
    sample.tank = Some(tank);
    sample.pump = (i == 1).then_some(pump);
    drawing.devices += 1;
    drawing.solid = 1;
    drawing.meter = Some(meter);
    if let Some(fault) = fault {
        frame.scene.pending = 1;
        match fault {
            "columns" => frame.scene.columns -= 1,
            "sections" => frame.scene.current -= 1,
            "entities" => frame.solid = 0,
            "ack" => sample.ack = 0,
            "origin" => {
                let actual = if i == 0 {
                    &mut sample.tank
                } else {
                    &mut sample.pump
                };
                actual.as_mut().unwrap().origin[0] += 1;
            }
            "inventory" => sample.inventory += 1,
            "source" => sample.source += 1,
            "readback" => frame.saved = true,
            "capture" | "panel" | "surface" => (),
            _ => unreachable!(),
        }
        assert!(
            r.advance(Page {
                frame: &frame,
                layout: &layout,
                drawing: &drawing,
                surface_ready: fault != "surface",
                after: Panel::None,
                after_consumes: fault == "panel",
                capture: if fault == "capture" {
                    Capture::Free
                } else {
                    Capture::Captured
                },
                sample: Some(sample),
            })
            .is_err(),
            "{fault}"
        );
        return Ok(());
    }
    for pending in [2, 1] {
        frame.scene.pending = pending;
        assert!(step(&mut r, &frame, &drawing, &sample, true)?.is_none());
        assert_eq!(r.stage, Stage::Placed(i));
        assert!(r.shot.is_none());
        assert_eq!(r.live.as_ref().unwrap().tick, sample.tick);
        sample.tick += 1;
    }
    frame.scene.pending = 0;
    let (next, expected) = if i == 0 {
        assert!(matches!(
            step(&mut r, &frame, &drawing, &sample, true)?,
            Some(Batch::Key(Key::Digit(8)))
        ));
        assert_eq!(r.stage, Stage::MeterSlot);
        sample.tick += 1;
        assert!(step(&mut r, &frame, &drawing, &sample, true)?.is_none());
        sample.slot = 7;
        sample.selected = Some(authority::ITEMS[2]);
        sample.preview = None;
        assert!(step(&mut r, &frame, &drawing, &sample, true)?.is_none());
        drawing.preview = 0;
        drawing.calls[1] = 1;
        assert!(step(&mut r, &frame, &drawing, &sample, true)?.is_none());
        assert!(r.shot.is_none());
        drawing.calls[1] = 0;
        (Stage::Meter, route::meter_aim(meter, sample.eye))
    } else {
        (Stage::Pump, route::pump_aim(dev.origin))
    };
    assert!(
        matches!(step(&mut r, &frame, &drawing, &sample, true)?, Some(Batch::Aim(p)) if p == expected)
    );
    assert_eq!(r.stage, next);
    if i == 0 {
        sample.target = Some(tank.id);
        sample.readings = json!({"liquid_m3":[0.,23.399],"pressure_pa":101325.});
        drawing.labels = 5;
        drawing.glyphs = 48;
        drawing.bounds = Some([727., 205., 830., 338.]);
        drawing.rows = vec![
            json!([1, "Tag", "TK  常压罐  #1"]),
            json!([1, "Quantity", "液量  0.0%"]),
            json!([1, "Volume", "0.000 / 23.399 m³"]),
            json!([1, "Pressure", "绝压  101.33 kPa"]),
            json!([1, "Range", "显示 0–200 kPa"]),
        ];
        let read = |r: &mut Route, f: &Presented, d: &Drawing, s: &Sample, id| {
            r.advance(Page {
                frame: f,
                layout: &Layout::meter_view(id),
                drawing: d,
                surface_ready: true,
                after: Panel::None,
                after_consumes: false,
                capture: Capture::Captured,
                sample: Some(s.clone()),
            })
        };
        assert!(read(&mut r, &frame, &drawing, &sample, 1)?.is_none());
        assert_eq!(r.shot, Some("meter.png"));
        frame.saved = true;
        assert!(read(&mut r, &frame, &drawing, &sample, 2).is_err());
        sample.preview = Some((tank.origin, true));
        assert!(read(&mut r, &frame, &drawing, &sample, 1).is_err());
        sample.preview = None;
        drawing.calls[1] = 1;
        assert!(read(&mut r, &frame, &drawing, &sample, 1).is_err());
        drawing.calls[1] = 0;
        drawing.bounds = Some([727., 366., 829., 493.]);
        assert!(read(&mut r, &frame, &drawing, &sample, 1).is_err());
        drawing.bounds = Some([727., 205., 830., 338.]);
        assert!(matches!(
            read(&mut r, &frame, &drawing, &sample, 1)?,
            Some(Batch::Key(Key::E))
        ));
    }
    Ok(())
}
