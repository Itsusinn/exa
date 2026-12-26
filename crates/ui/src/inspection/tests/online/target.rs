//! Capture the HUD from live published readings, between closing and reopening E.
use super::*;
use crate::{build::Hints, painter::Probe};

pub(super) fn shots(child: &str) -> impl FnMut(&mut Driver, &str, [u32; 2], f32, &[&str]) {
    let mut probe = pollster::block_on(Probe::isolated(child)).unwrap();
    let ctx = Context::default();
    theme::style(&ctx);
    theme::fonts::install_for_test(&ctx).unwrap();
    let mut hints = Hints::default();
    move |d: &mut Driver, name: &str, pixels: [u32; 2], scale: f32, labels: &[&str]| {
        d.time += 1. / 30.;
        let screen = vec2(pixels[0] as f32, pixels[1] as f32) / scale;
        let mut raw = RawInput {
            screen_rect: Some(Rect::from_min_size(Pos2::ZERO, screen)),
            focused: true,
            time: Some(d.time),
            ..Default::default()
        };
        raw.viewports
            .get_mut(&raw.viewport_id)
            .unwrap()
            .native_pixels_per_point = Some(scale);
        let frame = d.game.frame();
        d.menu.sync(&frame);
        let mut view = hud::View::new(&d.game, Panel::None, &d.settings);
        view.hint = hints.update(&d.game, Panel::None, Duration::from_secs_f64(d.time));
        let mut overlay = d.hud.begin(&ctx, &frame, &mut raw, view);
        let mut out = d.menu.run_with(&ctx, raw, &frame, |ui| {
            assert!(overlay.show(ui).is_none());
        });
        assert!(!overlay.finish(&ctx).consumed);
        for label in labels.iter().copied().chain(["E 查看设备"]) {
            let matches = out.full.shapes.iter().filter(|shape| matches!(&shape.shape,
                egui::Shape::Text(t) if t.galley.text().contains(label)
                && !t.galley.elided
                && shape.clip_rect.expand(0.51).contains_rect(t.galley.rect.translate(t.pos.to_vec2()))
            )).count();
            if matches != 1 {
                out.full.drop_without_applying_deltas();
                panic!("Expected complete {label} in {name}, got {matches}");
            }
        }
        probe
            .capture(
                &ctx,
                &mut out.full,
                name,
                pixels,
                wgpu::TextureFormat::Rgba8UnormSrgb,
            )
            .unwrap();
    }
}

pub(super) fn shift(edge: Edge) -> input::Event<'static> {
    let key = Key::ShiftLeft;
    input::Event::Key {
        physical: key,
        logical: key,
        edge,
        modifiers: Default::default(),
    }
}

pub(super) fn tower(d: &mut Driver, restart: bool) {
    use super::circuit::{capture, find};
    use exa_client_runtime::design::Phase;
    let tower = find(&d.game, [0, 81, 16]);
    let design = tower.column_design.clone().unwrap();
    let three = tower.kind == Kind::Column;
    let mut shot = shots(if restart { "reopened" } else { "tower" });
    assert!(d.game.column_temperatures().is_none());
    capture(&mut d.game);
    if restart && d.game.industry().unwrap().selected.is_some() {
        // Reopening may restore the pipe tool. Stow it through the actual inventory.
        use exa_client_runtime::inventory::Slot;
        let g = &mut d.game;
        let bag = &g.frame().world.inventory;
        let from = bag.selected;
        let to = bag.slots.iter().position(Option::is_none).unwrap() as u8;
        let intent = tap(g, Key::Tab, false).intent.unwrap();
        assert_eq!(intent.command, input::Command::Open(Panel::Inventory));
        let _ = g.set_ui(controller::Ui {
            panel: Panel::Inventory,
            focus: Focus::Control,
            ..Default::default()
        });
        let inv = g.inventory().unwrap();
        let action = inv
            .drop_on(inv.drag(Slot::Player(from)).unwrap(), Slot::Player(to))
            .unwrap();
        assert_eq!(
            g.dispatch(g.frame().scope, Command::Inventory(action))
                .dispatch,
            Some(Ok(()))
        );
        wait(g, |g| {
            g.frame().world.inventory.slots[usize::from(from)].is_none()
        });
        let _ = g.set_ui(controller::Ui::default());
        capture(g);
    }
    let point = [1., 82.4, 17.];
    aim(&mut d.game, point);
    let _ = d.game.event(shift(Edge::Press), false);
    shot(
        d,
        "planning",
        [430, 370],
        1.25,
        &[
            "规划塔 · 未投运",
            "设计压力",
            "无在线测点",
            "无匹配设计温度",
        ],
    );
    let _ = d.game.event(shift(Edge::Release), false);
    if !restart {
        let g = &mut d.game;
        let j = tap(g, Key::J, false).intent.unwrap();
        let _ = g.open_design(&j).unwrap();
        let edit = g.design().unwrap().edit(design.clone()).unwrap();
        g.apply_design(edit).unwrap();
        let solve = g.design().unwrap().calculate().unwrap();
        g.apply_design(solve).unwrap();
        wait(g, |g| !g.design().unwrap().report.pending());
        let page = g.design().unwrap();
        assert_eq!(page.report.phase, Phase::Completed);
        let stages = &page.report.result.unwrap().stages;
        let n = usize::from(design.spec.trays);
        let [top, bottom, kettle] =
            [0, n - 1, n].map(|i| readings::kelvin(Some(stages[i].temperature_k)));
        let _ = g.set_ui(controller::Ui::default());
        assert!(g.column_temperatures().unwrap().matches(&design));
        capture(g);
        aim(g, point);
        shot(
            d,
            "brief",
            [1280, 800],
            1.,
            &["Shift 详情", "未投运", "设计压力"],
        );
        let _ = d.game.event(shift(Edge::Press), false);
        let trays = format!("设计值 · 顶板 {top} · 底板 {bottom}");
        let reboiler = format!("再沸器设计值 {kettle} · 无在线测点");
        for (name, size, scale) in [("large", [1280, 800], 1.875), ("narrow", [430, 370], 1.25)] {
            shot(d, name, size, scale, &[&trays, &reboiler]);
        }
        let _ = d.game.event(shift(Edge::Release), false);
        if three {
            let g = &mut d.game;
            let j = tap(g, Key::J, false).intent.unwrap();
            let _ = g.open_design(&j).unwrap();
            let mut changed = design.clone();
            changed.diameter += 1;
            for draft in [changed, design, Default::default()] {
                let edit = g.design().unwrap().edit(draft).unwrap();
                g.apply_design(edit).unwrap();
                assert!(g.column_temperatures().is_none());
            }
            let _ = g.set_ui(controller::Ui::default());
        }
    }
    let _ = d.game.release();
}
