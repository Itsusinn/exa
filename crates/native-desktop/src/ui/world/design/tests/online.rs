//! Run alone. Drive the real single-player server and simulate presentation confirmation after CPU layout.
use super::*;
use exa_native_client::{design::Phase, Flow};
use std::{
    fs,
    path::{Path, PathBuf},
    thread,
    time::{Duration, Instant},
};
use winit::{
    dpi::PhysicalPosition,
    event::{DeviceId, ElementState, Ime, MouseButton, WindowEvent},
};

#[track_caller]
fn wait(d: &mut Driver, ready: impl Fn(&Controls) -> bool) {
    let end = Instant::now() + Duration::from_secs(60);
    loop {
        let c = &mut d.controls;
        c.tick_world(0., &Forbidden);
        let f = c.game.frame();
        assert!(!f.local_error, "Session check failed: {:?}", f);
        if ready(c) {
            return;
        }
        assert!(
            Instant::now() < end && !matches!(f.flow, Flow::Home) && !f.world.dead(),
            "Session wait failed: {f:?}"
        );
        thread::sleep(Duration::from_millis(10));
    }
}

fn point(d: &mut Driver, x: f32, y: f32) {
    d.window(WindowEvent::CursorMoved {
        device_id: DeviceId::dummy(),
        position: PhysicalPosition::new(f64::from(x), f64::from(y)),
    });
}

fn capture(d: &mut Driver) {
    d.idle();
    point(d, 510., 320.);
    d.click();
    assert_eq!(d.controls.game.capture(), Capture::Captured);
}

fn command(d: &mut Driver, text: &str) {
    capture(d);
    d.tap(Key::Slash);
    assert!(d.controls.ui.editing());
    d.stroke(
        Logical::Character(text.into()),
        Some(text),
        ModifiersState::empty(),
    );
    expect(d, &format!("/{text}"));
    d.tap(Key::Enter);
    d.tap(Key::Escape);
    let tick = |c: &Controls| c.game.frame().world.online().unwrap().tick().unwrap();
    let until = tick(&d.controls) + 18;
    wait(d, |c| tick(c) >= until);
}

#[track_caller]
fn expect(d: &mut Driver, text: &str) {
    let (out, request) = draft(d);
    assert!(request.is_none());
    assert!(
        label(&out, text).is_some(),
        "Expected design text is not visible"
    );
    d.finish(out);
}

fn wait_notice(d: &mut Driver, text: &str) {
    let until = Instant::now() + Duration::from_secs(10);
    loop {
        d.controls.tick_world(0., &Forbidden);
        let out = d.layout();
        let found = label(&out, text).is_some();
        assert!(out.cue.is_none());
        d.finish(out);
        if found {
            return;
        }
        assert!(Instant::now() < until, "Timeout waiting for file receipt");
        thread::sleep(Duration::from_millis(5));
    }
}

fn hover(d: &mut Driver, name: &str) {
    let out = d.layout();
    let p = out
        .full
        .shapes
        .iter()
        .find_map(|s| match &s.shape {
            egui::Shape::Text(t) if t.galley.text() == name => Some(t.pos + t.galley.size() * 0.5),
            _ => None,
        })
        .expect("Missing design control");
    let scale = out.full.pixels_per_point;
    d.finish(out);
    point(d, p.x * scale, p.y * scale);
    d.idle();
}

fn mouse(d: &mut Driver, state: ElementState) {
    d.window(WindowEvent::MouseInput {
        device_id: DeviceId::dummy(),
        state,
        button: MouseButton::Left,
    });
}

fn click_request(d: &mut Driver, name: &str) -> (Output, Request) {
    hover(d, name);
    mouse(d, ElementState::Pressed);
    d.idle();
    mouse(d, ElementState::Released);
    let (out, request) = draft(d);
    assert_eq!(out.cue, Some(Cue::Click));
    (out, request.unwrap())
}

fn increase_trays(d: &mut Driver) {
    let (out, request) = click_request(d, "+");
    d.controls.dispatch_world(request, &Forbidden);
    d.finish(out);
}

fn type_value(d: &mut Driver, text: &str) {
    assert!(d.controls.ui.editing());
    d.stroke(
        Logical::Character("a".into()),
        Some("a"),
        ModifiersState::CONTROL,
    );
    d.stroke(
        Logical::Character(text.into()),
        Some(text),
        ModifiersState::empty(),
    );
}

fn replace(d: &mut Driver, text: &str) {
    d.idle();
    type_value(d, text);
}

fn edit(d: &mut Driver, text: &str) {
    replace(d, text);
    let (out, request) = draft(d);
    if let Some(request) = request {
        d.controls.dispatch_world(request, &Forbidden);
    }
    d.finish(out);
}

fn incomplete(out: &Output) {
    assert!(
        label(out, "请补全范围内的参数").is_some(),
        "Missing parameter warning"
    );
    assert!(out
        .full
        .shapes
        .iter()
        .any(|s| matches!(&s.shape, egui::Shape::Text(t) if t.galley.text() == "-")));
}

fn dropped_input(d: &mut Driver) {
    let before = d.controls.game.design().unwrap().revision();
    replace(d, "-");
    drop(d.layout());
    let out = d.layout();
    incomplete(&out);
    d.finish(out);
    replace(d, "1");
    drop(d.layout());
    expect(d, "请补全范围内的参数");
    // Continue typing to 12 without refocusing or selecting all. Never resend a dropped valid edit.
    assert!(d.controls.ui.editing());
    d.stroke(
        Logical::Character("2".into()),
        Some("2"),
        ModifiersState::empty(),
    );
    let (out, edit) = draft(d);
    assert!(label(&out, "塔高 14 m").is_some(), "Wrong tower height");
    drop(out);
    expect(d, "上次编辑未提交");
    d.controls.dispatch_world(edit.unwrap(), &Forbidden);
    let current = d.controls.game.design().unwrap();
    assert_eq!(current.revision(), before);
    assert_eq!(current.draft().spec.trays, 6);

    hover(d, "保存设计");
    mouse(d, ElementState::Pressed);
    drop(d.layout());
    mouse(d, ElementState::Released);
    let (out, request) = draft(d);
    assert!(request.is_none() && out.cue.is_none());
    d.finish(out);
    assert!(!d.controls.ui.paths.column_design.exists());
}

fn dropped_leave(d: &mut Driver) {
    let scope = d.controls.game.frame().scope;
    d.tap(Key::F6);
    edit(d, "-");
    let (release, leave) = click_request(d, "返回游戏");
    drop(release);
    // Drop the release frame. The next frame keeps the unfinished minus sign and cannot commit stale navigation.
    let next = d.layout();
    incomplete(&next);
    d.controls.dispatch_world(leave, &Forbidden);
    d.finish(next);
    assert_eq!(d.controls.game.frame().scope, scope);
    assert_eq!(d.controls.ui.world.ui.panel, Panel::Design);
    assert!(d.controls.game.design().is_some());
    let out = d.layout();
    incomplete(&out);
    d.finish(out);

    key(d, Key::Tab, false, false);
    let (out, inventory) = draft(d);
    drop(out);
    let next = d.layout();
    incomplete(&next);
    d.finish(next);
    d.controls.dispatch_world(inventory.unwrap(), &Forbidden);
    assert_eq!(d.controls.ui.world.ui.panel, Panel::Design);

    d.choose("返回游戏");
    assert_eq!(d.controls.ui.world.ui.panel, Panel::None);
    assert!(d.controls.game.design().is_none() && !d.controls.ui.editing());
    open(d);
    expect(d, "塔高 8 m");
}

fn open(d: &mut Driver) {
    capture(d);
    key(d, Key::J, false, false);
    assert_eq!(d.controls.game.capture(), Capture::Free);
    assert_eq!(d.controls.ui.world.ui.panel, Panel::Design);
    assert!(d.controls.ui.modal());
}

fn navigation(d: &mut Driver) {
    key(d, Key::J, false, true);
    assert_eq!(d.controls.game.capture(), Capture::Captured);
    key(d, Key::J, false, false);
    key(d, Key::Escape, false, false);
    key(d, Key::Tab, false, false);
    d.click();
    let (out, close) = draft(d);
    assert_eq!(out.cue, Some(Cue::Click));
    d.controls.dispatch_world(close.unwrap(), &Forbidden);
    d.finish(out);
    assert!(d.controls.game.design().is_none());
    assert_eq!(d.controls.ui.world.ui.panel, Panel::None);
    assert_eq!(d.controls.game.capture(), Capture::Free);

    open(d);
    key(d, Key::F6, false, false);
    expect(d, "二元蒸馏设计器");
    d.idle();
    let scope = d.controls.game.frame().scope;
    d.tap(Key::F6);
    key(d, Key::F6, true, false);
    edit(d, "13");
    expect(d, "请补全范围内的参数");
    d.window(WindowEvent::Ime(Ime::Preedit("三".into(), None)));
    key(d, Key::Escape, false, false);
    d.window(WindowEvent::Ime(Ime::Disabled));
    d.idle();
    assert_eq!(d.controls.ui.world.ui.panel, Panel::Design);
    edit(d, "7");
    assert_eq!(d.controls.game.design().unwrap().draft().spec.trays, 7);
    edit(d, "6");
    assert_eq!(scope, d.controls.game.frame().scope);
}

fn solve(d: &mut Driver) {
    d.choose("计算设计");
    assert!(d.controls.game.design().unwrap().report.pending());
    d.choose("取消计算");
    assert!(d.controls.game.design().unwrap().report.result.is_none());
    wait(d, |c| {
        c.game.design().unwrap().report.phase != Phase::WaitingForCancel
    });
    for attempt in 0..20 {
        d.choose("重新计算");
        wait(d, |c| !c.game.design().unwrap().report.pending());
        let report = d.controls.game.design().unwrap().report;
        if report.phase != Phase::Rejected {
            break;
        }
        assert!(
            attempt < 19 && report.message.contains("忙"),
            "Missing busy notice or too many retries"
        );
        thread::sleep(Duration::from_millis(50));
    }
    let view = d.controls.game.design().unwrap();
    assert_eq!(view.report.phase, Phase::Completed, "{:?}", view.report);
    let result = view.report.result.unwrap();
    assert_eq!(result.spec, view.draft().spec);
    assert_eq!(result.stages.len(), 7);
    assert!(result.max_energy_residual_w < 0.1 && result.max_component_residual_mol_s < 1e-6);
    assert!(result.condenser_duty_w > 0. && result.reboiler_duty_w > 0.);
    eprintln!("Recalculated after cancellation: {:?}", view.report);
    expect(d, "结果匹配当前参数");
    d.choose("逐级数据与复核");
    d.idle();
    expect(d, "独立复核");
    d.choose("编辑参数");
    d.idle();
    expect(d, "理想板数");
}

fn failed_save_on_blur(d: &mut Driver) {
    let path = d.controls.ui.paths.column_design.clone();
    assert!(!path.exists());
    fs::create_dir_all(&path).unwrap();
    d.choose("保存设计");
    d.controls.focus(false, &Forbidden);
    wait(d, |c| c.ui.design_shutdown(Shutdown::Exit).is_some());
    assert!(path.is_dir() && d.controls.game.design().is_none());
    fs::remove_dir(path).unwrap();
    d.controls.focus(true, &Forbidden);
    open(d);
    let out = d.layout();
    assert!(label(&out, "保存失败").is_none(), "Unexpected save error");
    d.finish(out);
}

fn late_import(d: &mut Driver) {
    d.choose("导入设计");
    wait(d, |c| {
        matches!(c.ui.world.design.files, files::Files::Ready(false, _))
    });
    // Reading is complete. A press and text arrived after layout. Process both on the next frame first.
    let out = d.layout();
    let p = out
        .full
        .shapes
        .iter()
        .find_map(|s| match &s.shape {
            egui::Shape::Text(t) if t.galley.text() == "8" => Some(t.pos + t.galley.size() * 0.5),
            _ => None,
        })
        .unwrap();
    let scale = out.full.pixels_per_point;
    point(d, p.x * scale, p.y * scale);
    d.click();
    d.finish(out);
    let out = d.layout();
    type_value(d, "9");
    d.finish(out);
    assert_eq!(d.controls.game.design().unwrap().draft().spec.trays, 8);
    let (out, request) = draft(d);
    d.controls.dispatch_world(request.unwrap(), &Forbidden);
    d.finish(out);
    d.idle();
    assert_eq!(d.controls.game.design().unwrap().draft().spec.trays, 9);
    edit(d, "8");
    eprintln!("Dropped stale import and routed pending digits to the original text field first");
}

fn files_and_build(d: &mut Driver) {
    let paths = d.controls.ui.paths.clone();
    let (out, lost) = click_request(d, "保存设计");
    drop(out);
    d.idle();
    d.controls.dispatch_world(lost, &Forbidden);
    assert_eq!(
        d.controls.ui.design_shutdown(Shutdown::Exit),
        Some(Shutdown::Exit)
    );
    assert!(!paths.column_design.exists());

    d.choose("导入设计");
    wait_notice(d, "导入失败");
    increase_trays(d);
    let view = d.controls.game.design().unwrap();
    let saved = view.draft().clone();
    assert_eq!(saved.spec.trays, 7);
    assert!(view.report.outdated && view.report.result.unwrap().spec.trays == 6);
    expect(d, "图表与复核仍显示上次结果");
    d.choose("保存设计");
    // Once accepted, file delivery survives dropped redraw and Escape navigation frames.
    assert_eq!(d.controls.ui.design_shutdown(Shutdown::Exit), None);
    drop(d.layout());
    key(d, Key::Escape, false, false);
    let (out, close) = draft(d);
    drop(out);
    wait_notice(d, "设计已保存到");
    d.controls.dispatch_world(close.unwrap(), &Forbidden);
    assert_eq!(d.controls.ui.world.ui.panel, Panel::Design);
    assert_eq!(exa_native_client::design::read(&paths).unwrap(), saved);

    increase_trays(d);
    let changed = d.controls.game.design().unwrap().draft().clone();
    assert_eq!(changed.spec.trays, 8);
    late_import(d);
    let (out, import) = click_request(d, "导入设计");
    d.controls.dispatch_world(import, &Forbidden);
    d.controls.focus(false, &Forbidden);
    d.finish(out);
    d.controls.focus(true, &Forbidden);
    open(d);
    expect(d, "尚未计算");
    assert_eq!(d.controls.game.design().unwrap().draft(), &changed);
    d.choose("导入设计");
    wait_notice(d, "已导入结构设计");
    assert_eq!(d.controls.game.design().unwrap().draft(), &saved);
    d.choose("用于建造");
    expect(d, "建造设计已冻结");
    increase_trays(d);
    assert_eq!(d.controls.game.industry().unwrap().column, Some(&saved));
    assert_eq!(d.controls.game.design().unwrap().draft(), &changed);
    d.tap(Key::Escape);
    capture(d);
    d.tap(Key::B);
    expect(d, "塔高 9");
    d.tap(Key::Escape);
    assert_eq!(exa_native_client::design::read(&paths).unwrap(), saved);
    eprintln!(
        "Frozen build draft {saved:?}, file {:?}",
        paths.column_design
    );

    // Finish the second confirmed save even on immediate exit. Keep only the last accepted draft on disk.
    open(d);
    d.idle();
    let (out, save) = click_request(d, "保存设计");
    d.controls.dispatch_world(save, &Forbidden);
    assert_eq!(d.controls.ui.design_shutdown(Shutdown::Exit), None);
    d.finish(out);
    let effects = d.controls.game.request_exit();
    d.controls.apply(effects, &Forbidden);
    wait(d, |c| {
        let f = c.game.frame();
        let world = exa_desktop::shutdown(f.flow, true, f.local_error);
        c.ui.design_shutdown(world) == Some(Shutdown::Exit)
            && !f.local_running
            && !f.shutdown_pending
    });
    assert_eq!(exa_native_client::design::read(&paths).unwrap(), changed);
    assert_eq!(
        fs::read_dir(paths.column_design.parent().unwrap())
            .unwrap()
            .count(),
        1
    );
    assert!(paths.world(false).is_file());
    eprintln!("Save finished and single-player server stopped");
}

#[test]
#[ignore = "Requires exclusive local IPv4 TLS QUIC sandbox and a fresh EXA_HOST_TEST_DIR"]
fn sandbox_design() {
    let root = PathBuf::from(std::env::var_os("EXA_HOST_TEST_DIR").unwrap());
    let target = Path::new(env!("CARGO_MANIFEST_DIR")).join("../../target");
    assert!(root.is_absolute());
    assert!(root
        .parent()
        .unwrap()
        .canonicalize()
        .unwrap()
        .starts_with(target.canonicalize().unwrap()));
    fs::create_dir(&root).unwrap();
    eprintln!("Isolated single-player sandbox {root:?}");
    let mut d = Driver::at(&["--singleplayer"], root.clone());
    assert_eq!(
        d.controls.ui.paths.column_design,
        root.join("exa/column-design.json")
    );
    for _ in 0..2 {
        let out = d.layout();
        assert!(!d.controls.finish_ui(out, true, None, &Forbidden));
    }
    wait(&mut d, |c| {
        let f = c.game.frame();
        f.flow == Flow::World && f.connected && f.local_running && f.world.body.grounded
    });
    relayout(&d);
    command(&mut d, "fly");
    wait(&mut d, |c| c.game.frame().world.flying);
    let y = d.controls.game.frame().world.body.position[1];
    command(&mut d, "tp ~ ~36 ~");
    wait(&mut d, |c| c.game.frame().world.body.position[1] > y + 34.);
    command(&mut d, "industry kit");
    wait(&mut d, |c| {
        c.game.industry().is_some_and(|b| b.route.held == 16)
    });
    capture(&mut d);
    let slot = d
        .controls
        .game
        .frame()
        .world
        .inventory
        .slots
        .iter()
        .position(|v| v.as_ref().is_some_and(|i| i.item_id == "exa:column"))
        .unwrap();
    assert!(slot < 9);
    d.tap(Key::Digit(slot as u8 + 1));
    wait(&mut d, |c| {
        c.game.industry().is_some_and(|b| b.slot() as usize == slot)
    });
    navigation(&mut d);
    dropped_input(&mut d);
    dropped_leave(&mut d);
    failed_save_on_blur(&mut d);
    solve(&mut d);
    files_and_build(&mut d);
}
