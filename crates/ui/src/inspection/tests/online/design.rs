//! Move a saved J draft to the construction panel using actual clipped text positions.
use super::circuit::capture;
use super::*;
use crate::{build, design};
use exa_client_runtime::settings::Paths;
use exa_protocol::{ColumnDesign, TankSize};

enum Page<'a> {
    Design(&'a mut design::Designer),
    Build(&'a mut build::Specs),
}
enum Output {
    Design(design::Output),
    Build(build::Output),
}

fn frame(
    d: &mut Driver,
    page: &mut Page<'_>,
    paths: &Paths,
    events: Vec<Event>,
    label: &str,
) -> (Output, Option<Pos2>) {
    frame_at(d, page, paths, events, label, 0)
}

fn frame_at(
    d: &mut Driver,
    page: &mut Page<'_>,
    paths: &Paths,
    events: Vec<Event>,
    label: &str,
    field: usize,
) -> (Output, Option<Pos2>) {
    let (index, count) = match page {
        Page::Design(_) => (9, 9),
        Page::Build(_) => (field + 1, 2),
    };
    d.time += 1. / 30.;
    let mut raw = RawInput {
        time: Some(d.time),
        screen_rect: Some(Rect::from_min_size(Pos2::ZERO, vec2(1240., 1050.))),
        focused: true,
        events,
        ..Default::default()
    };
    let f = d.game.frame();
    d.menu.sync(&f);
    let panel = match page {
        Page::Design(_) => Panel::Design,
        Page::Build(_) => Panel::Build,
    };
    let mut j = None;
    let mut b = None;
    match page {
        Page::Design(p) => j = Some(p.begin(&d.game, paths, &mut raw, true)),
        Page::Build(p) => b = Some(p.begin(&d.game, &mut raw, true)),
    }
    let view = hud::View::new(&d.game, panel, &d.settings);
    let mut overlay = d.hud.begin(&d.ctx, &f, &mut raw, view);
    let out = d.menu.run_with(&d.ctx, raw, &f, |ui| {
        let area = overlay.show(ui).unwrap();
        if let Some(p) = &mut j {
            p.show(ui, area);
        }
        if let Some(p) = &mut b {
            p.show(ui, area);
        }
        if ui.ctx().current_pass_index() == 0 {
            ui.ctx().request_discard("Repeat panel layout");
        }
    });
    assert_eq!(out.full.platform_output.num_completed_passes, 2);
    let mut point = None;
    let mut steps = 0;
    for shape in &out.full.shapes {
        let egui::Shape::Text(t) = &shape.shape else {
            continue;
        };
        if t.galley.text() != label {
            continue;
        }
        if matches!(label, "+" | "−") {
            steps += 1;
            if steps != index {
                continue;
            }
        }
        let rect = t.galley.rect.translate(t.pos.to_vec2());
        assert!(
            point.is_none()
                && !t.galley.elided
                && rect.is_positive()
                && shape.clip_rect.contains_rect(rect)
        );
        point = Some(rect.center());
    }
    if matches!(label, "+" | "−") {
        assert_eq!(steps, count);
    }
    out.full.drop_without_applying_deltas();
    assert!(!overlay.finish(&d.ctx).consumed);
    let result = if let Some(p) = j {
        Output::Design(p.finish(&d.ctx))
    } else {
        Output::Build(b.unwrap().finish(&d.ctx))
    };
    (result, point)
}

fn click(d: &mut Driver, page: Page<'_>, paths: &Paths, label: &str) -> Output {
    click_at(d, page, paths, label, 0)
}
fn click_at(
    d: &mut Driver,
    mut page: Page<'_>,
    paths: &Paths,
    label: &str,
    field: usize,
) -> Output {
    let local = matches!(page, Page::Build(_)) && matches!(label, "+" | "−");
    let mut events = vec![];
    let mut pos = None;
    for step in 0..5 {
        let (out, hit) = frame_at(d, &mut page, paths, events, label, field);
        let (click, action) = match &out {
            Output::Design(v) => {
                assert!(v.error.is_none() && v.consumed && v.ui.is_none());
                (v.cue, v.request.is_some())
            }
            Output::Build(v) => {
                assert!(v.error.is_none() && v.consumed && v.ui.is_none());
                (v.cue, v.request.is_some() || v.import.is_some())
            }
        };
        if step >= 3 {
            assert_eq!(hit, pos);
        }
        if step == 4 {
            assert_eq!(click, Some(Cue::Click));
            assert_eq!(action, !local);
            return out;
        }
        assert!(!action && click.is_none());
        pos = hit;
        events = if step < 2 {
            vec![]
        } else {
            pointer(hit.expect("No visible design control"), step == 2)
        };
    }
    unreachable!()
}

fn open(d: &mut Driver, paths: &Paths) -> design::Designer {
    assert!(!paths.column_design.try_exists().unwrap());
    capture(&mut d.game);
    let j = tap(&mut d.game, Key::J, false).intent.unwrap();
    let _ = d.game.open_design(&j).unwrap();
    let _ = d.game.set_ui(controller::Ui {
        panel: Panel::Design,
        focus: Focus::Control,
        ..Default::default()
    });
    let page = design::Designer::default();
    assert_eq!(d.game.design().unwrap().draft(), &ColumnDesign::default());
    page
}

fn design_action(
    d: &mut Driver,
    page: &mut design::Designer,
    paths: &Paths,
    label: &str,
) -> Result<(), design::Error> {
    let Output::Design(out) = click(d, Page::Design(page), paths, label) else {
        unreachable!()
    };
    if let Some(task) = out.request.unwrap().dispatch(page, &mut d.game, paths)? {
        let reply = thread::spawn(move || task.run()).join().unwrap();
        reply.dispatch(page, &mut d.game, paths)?;
    }
    Ok(())
}

pub(super) fn save(d: &mut Driver, paths: &Paths) {
    let mut page = open(d, paths);
    design_action(d, &mut page, paths, "保存设计").unwrap();
    assert_eq!(
        exa_client_runtime::design::read(paths).unwrap(),
        ColumnDesign::default()
    );
    leave(d, paths, page);
}

fn leave(d: &mut Driver, paths: &Paths, mut page: design::Designer) {
    let intent = tap(&mut d.game, Key::Escape, false).intent.unwrap();
    assert!(page.intent(&intent));
    let (Output::Design(out), _) =
        frame(d, &mut Page::Design(&mut page), paths, vec![], "保存设计")
    else {
        unreachable!()
    };
    let _ = d.game.set_ui(out.ui.unwrap());
    assert_eq!(d.game.capture(), Capture::Free);
}

pub(super) fn specs(d: &mut Driver, paths: &Paths, expected: &ColumnDesign, import: bool) {
    capture(&mut d.game);
    let b = tap(&mut d.game, Key::B, false).intent.unwrap();
    let ui = build::Specs::open(&d.game, &b).unwrap();
    let _ = d.game.set_ui(ui);
    let mut page = build::Specs::default();
    if import {
        let Output::Build(out) = click(d, Page::Build(&mut page), paths, "导入塔体设计")
        else {
            unreachable!()
        };
        let request = out.import.unwrap();
        let copy = paths.clone();
        let reply = thread::spawn(move || request.read(&copy)).join().unwrap();
        reply.dispatch(&mut page, &mut d.game).unwrap();
    }
    assert_eq!(d.game.industry().unwrap().column, Some(expected));
    let dimensions = format!(
        "直径 {} m · 塔高 {} m\n{} 块理想板 · 进料板 {}",
        expected.diameter,
        expected.size()[1],
        expected.spec.trays,
        expected.spec.feed_tray
    );
    let (_, pos) = frame(d, &mut Page::Build(&mut page), paths, vec![], &dimensions);
    assert!(pos.is_some());
    let Output::Build(out) = click(d, Page::Build(&mut page), paths, "应用并预览") else {
        unreachable!()
    };
    let ui = out
        .request
        .unwrap()
        .dispatch(&mut page, &mut d.game)
        .unwrap();
    let _ = d.game.set_ui(ui);
    eprintln!("Verified construction design, import={import}");
}

pub(super) fn freeze(d: &mut Driver, paths: &Paths, expected: &ColumnDesign) {
    let mut page = open(d, paths);
    for (step, diameter) in [("+", 3), ("−", 2), ("+", 3)] {
        design_action(d, &mut page, paths, step).unwrap();
        assert_eq!(d.game.design().unwrap().draft().diameter, diameter);
        design_action(d, &mut page, paths, "保存设计").unwrap();
        assert_eq!(
            exa_client_runtime::design::read(paths).unwrap().diameter,
            diameter
        );
    }
    for _ in 0..2 {
        design_action(d, &mut page, paths, "+").unwrap();
    }
    assert_eq!(d.game.design().unwrap().draft().diameter, 5);
    design_action(d, &mut page, paths, "导入设计").unwrap();
    assert_eq!(d.game.design().unwrap().draft(), expected);
    let file = &paths.column_design;
    let text = fs::read_to_string(file).unwrap();
    let invalid = [
        text.replace("\"schema\":1", "\"schema\":2"),
        text.replace(&expected.thermo_revision, "unsupported"),
        text.replace("\"trays\":6", "\"trays\":6.5"),
        text.replace("\"diameter\":3", "\"diameter\":3,\"result\":1"),
        text.replace("\"pressure_pa\":400000.0", "\"pressure_pa\":9e9"),
        " ".repeat(65537),
        r#"{"schema":1,"design":{"diameter":NaN}}"#.to_owned(),
    ];
    for bad in invalid {
        assert_ne!(bad, text);
        fs::write(file, &bad).unwrap();
        let result = design_action(d, &mut page, paths, "导入设计");
        fs::write(file, &text).unwrap();
        assert!(matches!(result, Err(design::Error::File(_))));
        assert_eq!(d.game.design().unwrap().draft(), expected);
        assert!(d.game.industry().unwrap().column.is_none());
    }
    let view = d.game.design().unwrap();
    assert_eq!(view.report.phase, exa_client_runtime::design::Phase::Ready);
    design_action(d, &mut page, paths, "用于建造").unwrap();
    design_action(d, &mut page, paths, "+").unwrap();
    assert_eq!(d.game.design().unwrap().draft().diameter, 4);
    assert_eq!(d.game.industry().unwrap().column, Some(expected));
    leave(d, paths, page);
    eprintln!(
        "Saved three versions, rejected seven bad imports, froze diameter 3 m without a solve"
    );
}

fn open_tank(d: &mut Driver, paths: &Paths) -> build::Specs {
    capture(&mut d.game);
    let key = tap(&mut d.game, Key::B, false).intent.unwrap();
    let ui = build::Specs::open(&d.game, &key).unwrap();
    let _ = d.game.set_ui(ui);
    assert_eq!(d.game.capture(), Capture::Free);
    let mut page = build::Specs::default();
    let (_, hit) = frame(d, &mut Page::Build(&mut page), paths, vec![], "应用并预览");
    assert!(hit.is_some());
    page
}

pub(super) fn tank(d: &mut Driver, paths: &Paths, size: TankSize) {
    let bag = d.game.frame().world.inventory.slots.clone();
    let mut page = open_tank(d, paths);
    for _ in 0..2 {
        assert!(page.intent(&tap(&mut d.game, Key::F6, false).intent.unwrap()));
        let (Output::Build(out), _) =
            frame(d, &mut Page::Build(&mut page), paths, vec![], "应用并预览")
        else {
            unreachable!()
        };
        assert!(out.ui.is_none() && out.consumed && out.request.is_none());
    }
    assert!(press(&mut d.game, input::Button::Right).dispatch.is_none());
    let _ = click(d, Page::Build(&mut page), paths, "+");
    assert!(page.intent(&tap(&mut d.game, Key::Escape, false).intent.unwrap()));
    let (Output::Build(cancel), _) =
        frame(d, &mut Page::Build(&mut page), paths, vec![], "应用并预览")
    else {
        unreachable!()
    };
    assert_eq!(cancel.ui, Some(controller::Ui::default()));
    let _ = d.game.set_ui(cancel.ui.unwrap());
    assert_eq!(d.game.industry().unwrap().tank, Some(TankSize::default()));
    let mut page = open_tank(d, paths);
    for field in [0, 0, 1, 1, 1] {
        let _ = click_at(d, Page::Build(&mut page), paths, "+", field);
    }
    let liters = exa_client_runtime::industry::capacity_m3(size).unwrap() * 1000.;
    assert!((liters - 65778.).abs() < 1.);
    let (_, hit) = frame(
        d,
        &mut Page::Build(&mut page),
        paths,
        vec![],
        &format!("有效容量  {liters:.1} L"),
    );
    assert!(hit.is_some());
    let Output::Build(out) = click(d, Page::Build(&mut page), paths, "应用并预览") else {
        unreachable!()
    };
    let ui = out
        .request
        .unwrap()
        .dispatch(&mut page, &mut d.game)
        .unwrap();
    let _ = d.game.set_ui(ui);
    assert_eq!(d.game.industry().unwrap().tank, Some(size));
    assert_eq!(d.game.frame().world.inventory.slots, bag);
    eprintln!("Tank capacity {liters:.1} L, panel click and cancellation preserved inventory");
}

pub(super) fn blur_tank(d: &mut Driver, paths: &Paths, size: TankSize) {
    let mut page = open_tank(d, paths);
    let Output::Build(out) = click(d, Page::Build(&mut page), paths, "应用并预览") else {
        unreachable!()
    };
    let _ = d.game.focus(false);
    page.reset();
    let _ = d.game.set_ui(controller::Ui::default());
    let _ = d.game.focus(true);
    assert_eq!(
        out.request.unwrap().dispatch(&mut page, &mut d.game),
        Err(CommandError::Stale)
    );
    assert_eq!(d.game.industry().unwrap().tank, Some(size));
    assert_eq!(d.game.capture(), Capture::Free);
}
