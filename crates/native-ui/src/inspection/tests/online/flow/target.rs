//! Capture the HUD from live published readings, between closing and reopening E.
use super::*;
use crate::{build::Hints, painter::Probe};

fn targets(d: &mut Driver) {
    let mut probe = pollster::block_on(Probe::isolated("devices")).unwrap();
    let ctx = Context::default();
    theme::style(&ctx);
    theme::fonts::install_for_test(&ctx).unwrap();
    let mut hints = Hints::default();
    let mut shot = |d: &mut Driver, name: &str, pixels: [u32; 2], scale: f32, labels: &[&str]| {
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
            assert_eq!(matches, 1, "Expected complete {label} in {name}");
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
    };
    teleport(&mut d.game, [-1.5, 81., 13.5], |_| true);
    capture(&mut d.game);
    aim(&mut d.game, [-1.5, 81.5, 16.5]);
    let pump = find(&d.game, [-2, 81, 16]);
    let rate = Instruments::read(pump).flow_m3_s.unwrap();
    assert!(rate > 0. && pump.enabled);
    let flow = readings::flow(Some(rate));
    let power = format!("液压功率 {:.3} W", rate * model::PUMP_PRESSURE_PA);
    shot(
        d,
        "pump",
        [1280, 800],
        1.,
        &["Shift 详情", "正向 +X", &flow],
    );
    let key = Key::ShiftLeft;
    let shift = |edge| input::Event::Key {
        physical: key,
        logical: key,
        edge,
        modifiers: Default::default(),
    };
    let _ = d.game.event(shift(Edge::Press), false);
    let labels = ["模型压升", "实际流向 −X → +X", &flow, &power];
    shot(d, "pump-large", [1280, 800], 1.875, &labels);
    shot(d, "pump-narrow", [430, 370], 1.25, &labels);
    aim(&mut d.game, [-0.5, 81.5, 16.5]);
    shot(
        d,
        "pipe",
        [1280, 800],
        1.875,
        &["直管 · −X → +X", &flow, "端口 0"],
    );
    aim(&mut d.game, [-3., 82.4, 17.]);
    shot(
        d,
        "tank",
        [1280, 800],
        1.875,
        &["水 · 液位", "净流入 −", "液量", "温度", "绝压"],
    );
    let _ = d.game.event(shift(Edge::Release), false);
    let _ = d.game.release();
    teleport(&mut d.game, [-5., 81., 25.5], |_| true);
    capture(&mut d.game);
    aim(&mut d.game, [-5., 82.4, 23.]);
    let _ = d.game.event(shift(Edge::Press), false);
    shot(
        d,
        "vessel",
        [430, 370],
        1.25,
        &["正丁烷", "正戊烷", "液位", "液量", "温度", "绝压"],
    );
    let _ = d.game.event(shift(Edge::Release), false);
    let _ = d.game.release();
}

#[test]
#[ignore = "Requires fresh thermal_flow::prepare, Vulkan, CJK fonts and exclusive loopback"]
fn device_target_pixels() {
    run("EXA_THERMAL_FLOW_RUN", "thermal-flow", |d, restart, _| {
        if !restart {
            exercise(d, targets);
        }
        stopped(d)
    });
}
