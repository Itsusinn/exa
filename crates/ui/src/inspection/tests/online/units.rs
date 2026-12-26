//! Native controls for the isolated finite-utility loop and independent liquid splitter.
use super::circuit::*;
use super::*;
use exa_protocol::{ReadingQuality, ThermalReading};

fn device_at(g: &Controller, id: u64) -> &Equipment {
    &g.frame().world.terrain.equipment[&id]
}

fn reading(g: &Controller, id: u64) -> Option<&ThermalReading> {
    Instruments::read(device_at(g, id)).thermal
}

fn open(d: &mut Driver, id: u64) {
    let (kind, origin, feet, point, ports) = match id {
        1 => (
            Kind::Reboiler,
            [0, 81, 16],
            [1.5, 81., 13.5],
            [1.5, 82., 16.5],
            5,
        ),
        2 => (
            Kind::Condenser,
            [6, 82, 16],
            [9.5, 81., 13.5],
            [8., 83., 16.5],
            4,
        ),
        21 => (
            Kind::Tee,
            [24, 81, 16],
            [24.5, 81., 13.5],
            [24.5, 81.5, 16.5],
            3,
        ),
        _ => unreachable!(),
    };
    inspect(d, kind, origin, feet, point, |g| {
        g.frame().world.terrain.equipment.len() == 64
    });
    let p = d.game.inspection().unwrap();
    assert_eq!(p.device.id, id);
    assert_eq!(p.ports().count(), ports);
    assert_eq!(p.draft.is_some(), id != 21);
    assert!(p.toggle_unit().is_some());
    let _ = d.pos(&Button::Close);
}

fn toggle(d: &mut Driver, on: bool) {
    assert_ne!(d.game.inspection().unwrap().device.unit_enabled, on);
    submit(
        d,
        if on { "启用单元" } else { "停止单元" },
        model::Change::Unit(on),
    );
    assert_eq!(d.game.inspection().unwrap().device.unit_enabled, on);
}

fn reboiler(d: &mut Driver) {
    open(d, 1);
    for id in [1, 2, 21] {
        assert!(!device_at(&d.game, id).unit_enabled);
    }
    let p = d.game.inspection().unwrap();
    assert_eq!(p.instruments().design_capacity_m3, Some(2.));
    let original = p.device.thermal.clone();
    visible(d, "设计容量　2000.000 L");
    expand(d);
    visible(d, "真实持液，液体口只出液，顶部口只出气，热水与烃不串料。");
    visible(d, "含有物料，禁止拆除");
    close(d);
    open(d, 1);
    edit_number(d, "70");
    d.process("目标温度");
    d.idle();
    visible(d, "持液温度（250–600 K）");
    edit_number(d, "340");
    let settings = ThermalSettings {
        mode: Mode::OutletTemperature,
        duty_fraction: 0.7,
        target_temperature_k: 340.,
    };
    toggle(d, true);
    let p = d.game.inspection().unwrap();
    assert_eq!(p.device.thermal, original);
    assert_eq!(p.draft.unwrap().settings, settings);
    assert_eq!(p.draft.unwrap().revision, p.device.revision);
    submit(d, "应用热控设定", model::Change::Thermal(settings));
    close(d);
}

fn condenser(d: &mut Driver) {
    open(d, 2);
    d.process("目标温度");
    d.idle();
    visible(d, "工艺出口温度（250–600 K）");
    d.process("重读当前设置");
    toggle(d, true);
    wait(&mut d.game, |g| {
        reading(g, 1).is_some_and(|t| t.quality == ReadingQuality::Available && t.heat_w > 0.1)
            && reading(g, 2).is_some_and(|t| {
                t.quality == ReadingQuality::Available
                    && t.heat_w < -0.1
                    && t.vapor_fraction.is_some()
                    && t.flow_m3_s[1].abs() > 1e-9
            })
    });
    d.idle();
    let t = reading(&d.game, 2).unwrap();
    let fraction = t.vapor_fraction.unwrap();
    assert!(fraction > 0. && fraction < 1.);
    visible(
        d,
        &format!("工艺出口气相摩尔分率　{:.3} %", fraction * 100.),
    );
    let rate = readings::flow(Some(t.flow_m3_s[1]));
    assert!(d
        .complete
        .iter()
        .any(|s| s.starts_with(&format!("冷却水　{rate}　入口 "))));
    eprintln!(
        "Reboiler heat {} W, condenser heat {} W, vapor fraction {fraction}",
        reading(&d.game, 1).unwrap().heat_w,
        t.heat_w
    );
    d.process("重读当前设置");
    edit_number(d, "75");
    submit(
        d,
        "应用热控设定",
        model::Change::Thermal(ThermalSettings {
            mode: Mode::Manual,
            duty_fraction: 0.75,
            target_temperature_k: 330.,
        }),
    );
    d.idle();
    expand(d);
    visible(d, "不持液，工艺出口可能部分冷凝。");
    assert!(!d.labels.contains("正丁烷　液相") && !d.labels.contains("正戊烷　液相"));
    close(d);
}

fn pool(d: &mut Driver) {
    open(d, 1);
    wait(&mut d.game, |g| {
        reading(g, 1).is_some_and(|t| t.quality == ReadingQuality::Available)
    });
    d.idle();
    let t = reading(&d.game, 1).unwrap().clone();
    expand(d);
    for (i, (key, name)) in [
        ("icheme:n_butane", "正丁烷"),
        ("icheme:n_pentane", "正戊烷"),
    ]
    .into_iter()
    .enumerate()
    {
        let liquid = t.liquid_moles[i];
        let gas = t.vapor_moles[i];
        let total = device_at(&d.game, 1)
            .contents
            .iter()
            .find(|m| m.material == key)
            .unwrap()
            .moles;
        assert!(liquid > 0. && gas > 0. && (liquid + gas - total).abs() < 1e-5);
        visible(
            d,
            &format!("{name}　液相 {liquid:.3} mol　气相 {gas:.3} mol"),
        );
    }
    close(d);
}

fn split(d: &mut Driver) {
    open(d, 21);
    assert!(!d.labels.contains("热控草稿"));
    expand(d);
    visible(d, "仅支持单入口、双出口液体分流。");
    let amounts = |g: &Controller| {
        [20, 22, 23].map(|id| {
            device_at(g, id)
                .contents
                .iter()
                .map(|c| c.moles)
                .sum::<f64>()
        })
    };
    let before = amounts(&d.game);
    toggle(d, true);
    wait(&mut d.game, |g| {
        let current = amounts(g);
        current[0] < before[0] && current[1] > before[1] && current[2] > before[2]
    });
    toggle(d, false);
    let after = amounts(&d.game);
    assert!((after.iter().sum::<f64>() - before.iter().sum::<f64>()).abs() < 1e-5);
    eprintln!("Tee moles {before:?} -> {after:?}");
    close(d);
}

fn snapshot(g: &Controller) -> Vec<Equipment> {
    let mut all = g
        .frame()
        .world
        .terrain
        .equipment
        .values()
        .cloned()
        .collect::<Vec<_>>();
    for device in &mut all {
        device.reading = None;
    }
    all.sort_unstable_by_key(|d| d.id);
    assert_eq!(all.len(), 64);
    all
}

fn isolate(d: &mut Driver) {
    open(d, 2);
    toggle(d, false);
    let stopped = snapshot(&d.game);
    let tick = |g: &Controller| g.frame().world.online().unwrap().tick().unwrap();
    let end = tick(&d.game) + 21;
    wait(&mut d.game, |g| tick(g) >= end);
    assert!(
        snapshot(&d.game) == stopped,
        "Stopped units changed inventory or controls"
    );
    close(d);
}

#[test]
#[ignore = "Requires a new EXA_UNITS_RUN from industry units::prepare and exclusive loopback"]
fn process_units() {
    exercise(|_, _| {});
}

fn exercise(mut inspect_target: impl FnMut(&mut Driver, u64)) {
    let mut saved = None;
    run("EXA_UNITS_RUN", "units", |d, restart, _| {
        if !restart {
            reboiler(d);
            condenser(d);
            inspect_target(d, 2);
            pool(d);
            inspect_target(d, 1);
            split(d);
            isolate(d);
        }
        open(d, 1);
        visible(d, "单元许可开启");
        visible(d, "当前热控　目标温度 340 K");
        assert!(device_at(&d.game, 1).unit_enabled);
        for id in [2, 21] {
            assert!(!device_at(&d.game, id).unit_enabled);
        }
        let all = snapshot(&d.game);
        if let Some(first) = &saved {
            assert!(&all == first, "Reopened facts differ");
        } else {
            saved = Some(all);
        }
        let out = d.click(&Button::Close);
        let _ = d.page.set_ui(&mut d.game, out.ui.unwrap());
        assert!(d.game.inspection().is_none());
        [1, 2, 21].map(|id| device_at(&d.game, id).revision)
    });
}

#[cfg(feature = "gpu")]
#[test]
#[ignore = "Requires fresh units::prepare, Vulkan, CJK fonts and exclusive loopback"]
fn unit_target_pixels() {
    let mut shot = target::shots("units");
    exercise(|d, id| {
        // Applying a control clears the previous sample until the next process update.
        wait(&mut d.game, |g| {
            reading(g, id).is_some_and(|t| t.quality == ReadingQuality::Available)
        });
        capture(&mut d.game);
        let (name, point, fields) = if id == 1 {
            (
                "reboiler",
                [1.5, 82., 16.5],
                ["持液温度", "净流入", "热水 +", "液量"],
            )
        } else {
            (
                "condenser",
                [8., 83., 16.5],
                ["工艺侧 +", "冷却水 +", "工艺出口气相摩尔分率", "手动 75%"],
            )
        };
        aim(&mut d.game, point);
        let t = reading(&d.game, id).unwrap();
        let heat = readings::value(Some(t.heat_w / 1000.), "kW", true);
        let output = readings::kelvin(t.outlet_temperature_k[0]);
        shot(d, name, [1280, 800], 1., &[&heat, "许可开", "Shift 详情"]);
        let _ = d.game.event(target::shift(Edge::Press), false);
        let mut labels = fields.to_vec();
        labels.extend([heat.as_str(), &output]);
        shot(d, &format!("{name}-large"), [1280, 800], 1.875, &labels);
        shot(d, &format!("{name}-narrow"), [430, 370], 1.25, &labels);
        let _ = d.game.event(target::shift(Edge::Release), false);
        let _ = d.game.release();
    });
}
