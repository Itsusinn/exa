//! Move a saved J draft to the construction panel using actual clipped text positions.
use super::*;
use crate::{build, design};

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
    let mut raw = RawInput {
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
    for shape in &out.full.shapes {
        let egui::Shape::Text(t) = &shape.shape else {
            continue;
        };
        if t.galley.text() != label {
            continue;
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
    out.full.drop_without_applying_deltas();
    assert!(!overlay.finish(&d.ctx).consumed);
    let result = if let Some(p) = j {
        Output::Design(p.finish(&d.ctx))
    } else {
        Output::Build(b.unwrap().finish(&d.ctx))
    };
    (result, point)
}

fn click(d: &mut Driver, mut page: Page<'_>, paths: &Paths, label: &str) -> Output {
    let mut events = vec![];
    let mut pos = None;
    for step in 0..5 {
        let (out, hit) = frame(d, &mut page, paths, events, label);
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
            assert!(action);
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

pub(super) fn save(d: &mut Driver, paths: &Paths) {
    assert!(!paths.column_design.try_exists().unwrap());
    capture(&mut d.game);
    let j = tap(&mut d.game, Key::J, false).intent.unwrap();
    let _ = d.game.open_design(&j).unwrap();
    let _ = d.game.set_ui(controller::Ui {
        panel: Panel::Design,
        focus: Focus::Control,
        ..Default::default()
    });
    let mut page = design::Designer::default();
    assert_eq!(d.game.design().unwrap().draft(), &ColumnDesign::default());
    let Output::Design(out) = click(d, Page::Design(&mut page), paths, "保存设计") else {
        unreachable!()
    };
    let task = out
        .request
        .unwrap()
        .dispatch(&mut page, &mut d.game, paths)
        .unwrap()
        .unwrap();
    let reply = thread::spawn(move || task.run()).join().unwrap();
    reply.dispatch(&mut page, &mut d.game, paths).unwrap();
    assert_eq!(
        exa_native_client::design::read(paths).unwrap(),
        ColumnDesign::default()
    );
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

pub(super) fn import(d: &mut Driver, paths: &Paths) {
    capture(&mut d.game);
    let b = tap(&mut d.game, Key::B, false).intent.unwrap();
    let ui = build::Specs::open(&d.game, &b).unwrap();
    let _ = d.game.set_ui(ui);
    let mut page = build::Specs::default();
    let Output::Build(out) = click(d, Page::Build(&mut page), paths, "导入塔体设计") else {
        unreachable!()
    };
    let request = out.import.unwrap();
    let copy = paths.clone();
    let reply = thread::spawn(move || request.read(&copy)).join().unwrap();
    reply.dispatch(&mut page, &mut d.game).unwrap();
    assert_eq!(
        d.game.industry().unwrap().column,
        Some(&ColumnDesign::default())
    );
    let Output::Build(out) = click(d, Page::Build(&mut page), paths, "应用并预览") else {
        unreachable!()
    };
    let ui = out
        .request
        .unwrap()
        .dispatch(&mut page, &mut d.game)
        .unwrap();
    let _ = d.game.set_ui(ui);
    eprintln!("Saved and imported tower design through J and B");
}
