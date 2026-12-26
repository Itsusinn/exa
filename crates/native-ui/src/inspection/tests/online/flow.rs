//! Exercise live heat exchange through the virtual inspection UI.
use super::circuit::*;
use super::*;
use exa_protocol::{ControlState, ReadingQuality, ThermalReading};

#[cfg(feature = "gpu")]
mod target;

fn reading(g: &Controller) -> Option<&ThermalReading> {
    Instruments::read(find(g, [0, 81, 16])).thermal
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
    inspect(d, kind, origin, feet, point, |g| {
        g.frame().world.terrain.equipment.len() == 12 && reading(g).is_some()
    });
    let p = d.game.inspection().unwrap();
    if kind == Kind::HeatExchanger {
        let ports = p.ports().map(|p| p.circuit).collect::<Vec<_>>();
        assert_eq!(ports.len(), 4);
        for c in [0, 1] {
            assert_eq!(ports.iter().filter(|v| **v == c).count(), 2);
        }
    }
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
    expand(d);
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

fn exercise(d: &mut Driver, observe: impl FnOnce(&mut Driver)) {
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
    observe(d);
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
    run("EXA_THERMAL_FLOW_RUN", "thermal-flow", |d, restart, _| {
        if !restart {
            exercise(d, |_| {});
        }
        let revision = stopped(d);
        if restart {
            vessel(d);
        }
        revision
    });
}
