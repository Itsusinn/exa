use super::super::target::{shift, shots};
use super::*;

fn targets(d: &mut Driver) {
    let mut shot = shots("devices");
    capture(&mut d.game);
    aim(&mut d.game, [1., 81.5, 17.5]);
    let t = reading(&d.game).unwrap();
    let heat = readings::value(Some(t.heat_w / 1000.), "kW", true);
    let sides = [0, 1].map(|i| {
        format!(
            "进 {} → 出 {}",
            readings::kelvin(t.inlet_temperature_k[i]),
            readings::kelvin(t.outlet_temperature_k[i])
        )
    });
    shot(
        d,
        "heat",
        [1280, 800],
        1.,
        &["Shift 详情", "A 侧 → B 侧", &heat],
    );
    let _ = d.game.event(shift(Edge::Press), false);
    let labels = [heat.as_str(), &sides[0], &sides[1], "目标温度 340 K"];
    shot(d, "heat-large", [1280, 800], 1.875, &labels);
    shot(d, "heat-narrow", [430, 370], 1.25, &labels);
    let _ = d.game.event(shift(Edge::Release), false);
    let _ = d.game.release();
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
