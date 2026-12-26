use super::*;
use crate::inspection::tests::device;
use exa_protocol::{
    ControlState, Equipment, EquipmentKind as Kind, EquipmentReading, MaterialAmount,
    ReadingQuality, ThermalReading, UtilityInventory,
};

fn aimed() -> Driver {
    let mut d = Driver::new();
    let _ = d
        .game
        .event(input::Event::Button(Button::Left, Edge::Press), false);
    d.redraw = true;
    d
}

fn measured(kind: Kind, q: f64) -> Equipment {
    let mut e = device(kind);
    e.enabled = kind == Kind::Pump;
    e.unit_enabled = kind == Kind::Tee;
    e.reading = Some(EquipmentReading {
        temperature_k: None,
        pressure_pa: None,
        volume_m3: 0.,
        capacity_m3: 0.,
        flow_m3_s: q,
        status: if q == 0. { "idle" } else { "flowing" }.into(),
        thermal: None,
    });
    e
}

fn install(d: &mut Driver, e: &Equipment) {
    d.world.terrain.equipment.insert(e.id, e.clone());
    d.target = Some(Target::Equipment {
        id: e.id,
        revision: e.revision,
    });
}

fn check(d: &mut Driver, e: &Equipment, labels: &[&str]) {
    install(d, e);
    d.idle();
    for label in labels {
        assert!(d.labels.contains(label), "Missing {label} in {}", d.labels);
    }
    assert_eq!(d.labels.matches("E 查看设备").count(), 1);
}

#[test]
fn current_device_must_match_and_yield_to_actors_tools_and_panels() {
    let mut d = aimed();
    let mut pump = measured(Kind::Pump, 0.002);
    check(&mut d, &pump, &["Shift 详情", "流量 +2.000 L/s"]);
    assert!(!d.labels.contains("液压功率"));
    shift(&mut d, Edge::Press);
    d.idle();
    assert!(d.labels.contains("液压功率 100.000 W"));
    for actor in [
        ActorHint::Obscured,
        ActorHint::Zombie {
            hp: 1,
            max_hp: 10,
            distance: 1.,
        },
    ] {
        d.actor = Some(actor);
        d.idle();
        assert!(!d.labels.contains("液压功率") && !d.labels.contains("E 查看"));
    }
    d.actor = None;
    for text in ["铺管 · 右键选起点", "管道 · 右键建造", "V 检查车辆"] {
        let _ = d.layout(
            vec![],
            Some((
                Hint {
                    text,
                    invalid: false,
                },
                None,
            )),
            |_| {},
        );
        assert!(d.labels.contains(text) && !d.labels.contains("液压功率"));
    }
    d.panel = Panel::Inspection;
    d.idle();
    assert!(!d.labels.contains("液压功率"));
    d.panel = Panel::None;
    pump.revision += 1;
    d.world.terrain.equipment.insert(pump.id, pump.clone());
    d.idle();
    assert!(!d.labels.contains("液压功率") && !d.labels.contains("E 查看"));
    check(&mut d, &pump, &["液压功率 100.000 W"]);
    d.world.terrain.equipment.remove(&pump.id);
    d.idle();
    assert!(!d.labels.contains("液压功率") && !d.labels.contains("E 查看"));
    d.target = None;
    d.world.terrain.equipment.insert(pump.id, pump);
    d.idle();
    assert!(!d.labels.contains("液压功率"));
}

#[test]
fn pipe_flow_uses_ports_even_when_the_revision_and_axis_do_not_change() {
    let mut d = aimed();
    shift(&mut d, Edge::Press);
    let mut pipe = measured(Kind::Pipe, 0.003);
    pipe.axis = 2;
    check(&mut d, &pipe, &["直管 · −Z → +Z · +3.000 L/s"]);
    pipe.pipe_ends = Some([1, 2]);
    check(&mut d, &pipe, &["弯管 · +X → −Y", "端口 0 +X · 端口 1 −Y"]);
    pipe.reading.as_mut().unwrap().flow_m3_s = -0.0000001;
    check(&mut d, &pipe, &["−Y → +X · −<0.0005 L/s"]);
    pipe.reading = measured(Kind::Pipe, -0.).reading;
    check(&mut d, &pipe, &["无流 · 0.000 L/s"]);
    pipe.reading = None;
    check(&mut d, &pipe, &["流向未测", "绝压 未测"]);
    assert!(!d.labels.contains("→") && !d.labels.contains("L/s") && !d.labels.contains("无流"));
}

#[test]
fn controls_do_not_substitute_for_actual_power_or_direction() {
    let mut d = aimed();
    shift(&mut d, Edge::Press);
    let mut pump = measured(Kind::Pump, -0.02);
    pump.pump_reversed = true;
    check(
        &mut d,
        &pump,
        &[
            "设定开启 · 反向 −X",
            "实际流向 +X → −X",
            "绝压 未测",
            "模型压升 50 kPa",
            "液压功率 1000.000 W",
        ],
    );
    pump.pump_reversed = false;
    check(
        &mut d,
        &pump,
        &["正向 +X", "实际流向 +X → −X", "液压功率 未测"],
    );
    pump.reading = measured(Kind::Pump, 0.).reading;
    check(&mut d, &pump, &["无流", "液压功率 0.000 W"]);
    pump.reading.as_mut().unwrap().status = "暂停：供电不足。".into();
    check(&mut d, &pump, &["供电不足", "流量 未测", "液压功率 未测"]);
    assert!(!d.labels.contains("无流") && !d.labels.contains("→"));
    pump.enabled = false;
    pump.reading = None;
    check(&mut d, &pump, &["设定关闭", "流量 未测"]);
    let mut valve = measured(Kind::Valve, -0.001);
    valve.opening = 1.;
    check(&mut d, &valve, &["开度 100% · +X → −X"]);
    valve.opening = 0.;
    valve.reading = measured(Kind::Valve, 0.).reading;
    check(&mut d, &valve, &["开度 0% · 无流"]);
}

fn storage() -> Equipment {
    let mut vessel = measured(Kind::Vessel, -0.003);
    let r = vessel.reading.as_mut().unwrap();
    r.temperature_k = Some(314.);
    r.pressure_pa = Some(171510.);
    r.capacity_m3 = 7.;
    r.volume_m3 = 0.25;
    for key in ["icheme:n_butane", "icheme:n_pentane"] {
        vessel.contents.push(MaterialAmount {
            material: key.into(),
            moles: 1000.,
        });
    }
    vessel
}

#[test]
fn contents_liquid_limits_and_splitter_throughput() {
    let mut d = aimed();
    shift(&mut d, Edge::Press);
    let mut vessel = storage();
    check(
        &mut d,
        &vessel,
        &[
            "正丁烷、正戊烷",
            "液位 3.571 %",
            "250.000 L / 7000.000 L",
            "314.000 K",
            "171.510 kPa",
            "净流入 −3.000 L/s",
        ],
    );
    vessel.reading.as_mut().unwrap().volume_m3 = 7.;
    check(&mut d, &vessel, &["液位 100.000 %"]);
    vessel.reading.as_mut().unwrap().volume_m3 = 7.01;
    check(&mut d, &vessel, &["液量未测", "设计容量"]);
    vessel.reading.as_mut().unwrap().volume_m3 = f64::NAN;
    check(&mut d, &vessel, &["液位 未测", "净流入 未测", "绝压 未测"]);
    assert!(!d.labels.contains("NaN"));
    check(&mut d, &device(Kind::Tank), &["空罐", "液位 未测"]);
    let mut tee = measured(Kind::Tee, 0.007);
    tee.reading.as_mut().unwrap().pressure_pa = Some(170000.);
    check(
        &mut d,
        &tee,
        &[
            "许可开启",
            "总流量 7.000 L/s",
            "主管 −X、+X · 支口 −Y",
            "170.000 kPa",
            "各口流向未测",
        ],
    );
    assert!(!d.labels.contains("→"));
}

#[test]
fn structural_contact_and_utility_stocks_are_independent_of_meter_availability() {
    let mut d = aimed();
    shift(&mut d, Edge::Press);
    let rack = device(Kind::PipeRack);
    check(&mut d, &rack, &["管架空闲"]);
    let mut other = device(Kind::Pipe);
    other.id += 1;
    d.world.terrain.equipment.insert(other.id, other.clone());
    check(&mut d, &rack, &["正在承托管道", "先拆管后拆架"]);
    other.kind = Kind::Cable;
    other.origin[2] += 1;
    d.world.terrain.equipment.insert(other.id, other);
    let mut g = device(Kind::Generator);
    g.utility = Some(UtilityInventory::Fuel(500));
    check(&mut d, &g, &["燃料余量　500 mJ", "近区接线面　+Z"]);
    check(
        &mut d,
        &device(Kind::Cable),
        &["供电状态未测", "近区接线面　+Z"],
    );
    check(
        &mut d,
        &device(Kind::WaterIntake),
        &["设定关闭", "原水采集"],
    );
    let mut machine = device(Kind::WaterPurifier);
    machine.utility = Some(UtilityInventory::DrinkingWater(64));
    check(&mut d, &machine, &["可取 64 份"]);
    assert!(!d.labels.contains("L/s"));
}

fn thermal(kind: Kind) -> Equipment {
    let mut e = measured(kind, 0.);
    e.unit_enabled = kind.is_process_unit();
    e.reading.as_mut().unwrap().thermal = Some(ThermalReading {
        quality: ReadingQuality::Available,
        control_state: ControlState::Limited,
        heat_w: 1200.,
        flow_m3_s: [-0.0000001, 0.003],
        inlet_temperature_k: [Some(300.), Some(370.)],
        outlet_temperature_k: [Some(310.), Some(360.)],
        vapor_fraction: Some(0.125),
        ..Default::default()
    });
    e
}

fn sample(e: &mut Equipment) -> &mut ThermalReading {
    e.reading.as_mut().unwrap().thermal.as_mut().unwrap()
}

#[test]
fn signed_heat_is_independent_of_flow_and_missing_channels_stay_missing() {
    let mut d = aimed();
    let mut e = thermal(Kind::HeatExchanger);
    check(
        &mut d,
        &e,
        &[
            "热控受限",
            "传入A 侧 +1.200 kW",
            "B 侧 → A 侧",
            "Shift 详情",
        ],
    );
    assert!(!d.labels.contains("310.000 K"));
    shift(&mut d, Edge::Press);
    check(
        &mut d,
        &e,
        &[
            "A 侧 反向 −<0.0005 L/s",
            "进 300.000 K → 出 310.000 K",
            "B 侧 +3.000 L/s",
            "进 370.000 K → 出 360.000 K",
        ],
    );
    assert!(!d.labels.contains("冷却水") && !d.labels.contains("热水"));
    sample(&mut e).heat_w = -0.01;
    sample(&mut e).inlet_temperature_k[1] = None;
    check(
        &mut d,
        &e,
        &["−<0.0005 kW", "A 侧 → B 侧", "进 未测 → 出 360.000 K"],
    );
    let t = sample(&mut e);
    t.quality = ReadingQuality::NoFlow;
    t.heat_w = -0.;
    t.flow_m3_s[0] = -0.;
    check(
        &mut d,
        &e,
        &[
            "换热流量不足",
            "0.000 kW · 无换热",
            "A 侧 无流 0.000 L/s",
            "B 侧 +3.000 L/s",
        ],
    );
    sample(&mut e).quality = ReadingQuality::Unavailable;
    check(&mut d, &e, &["热过程未测", "传入A 侧 未测", "B 侧 未测"]);
    assert!(!d.labels.contains("无流") && !d.labels.contains("kW"));
    sample(&mut e).heat_w = f64::NAN;
    check(&mut d, &e, &["读数异常", "传入A 侧 未测"]);
    e.reading = thermal(e.kind).reading;
    e.reading.as_mut().unwrap().status = "暂停：物性故障".into();
    check(&mut d, &e, &["物性故障", "传入A 侧 未测"]);
    assert!(!d.labels.contains("310.000 K") && !d.labels.contains("无换热"));
    e.reading = None;
    check(&mut d, &e, &["暂无运行读数", "传入A 侧 未测"]);
}

#[test]
fn switching_units_keeps_pool_net_flow_separate_from_process_outlet_and_plans() {
    let mut d = aimed();
    shift(&mut d, Edge::Press);
    let mut e = thermal(Kind::Reboiler);
    let r = e.reading.as_mut().unwrap();
    r.capacity_m3 = 2.;
    r.volume_m3 = 0.3;
    check(
        &mut d,
        &e,
        &[
            "热水 → 持液",
            "持液温度 310.000 K",
            "净流入 −<0.0005 L/s",
            "液量 300.000 L",
            "许可开",
        ],
    );
    assert!(!d.labels.contains("300.000 K") && !d.labels.contains("反向"));
    let mut c = thermal(Kind::Condenser);
    sample(&mut c).heat_w = -1300.;
    check(
        &mut d,
        &c,
        &[
            "工艺侧 → 冷却水",
            "工艺出口气相摩尔分率 12.500 %",
            "−1.300 kW",
        ],
    );
    assert!(!d.labels.contains("持液") && !d.labels.contains("液量"));
    c.unit_enabled = false;
    c.reading = None;
    check(&mut d, &c, &["许可关", "工艺出口气相摩尔分率 未测"]);
    for kind in [Kind::Column, Kind::RefluxColumn] {
        let mut tower = thermal(kind);
        check(
            &mut d,
            &tower,
            &[
                "规划塔 · 未投运",
                "设计压力 400.000 kPa",
                "6 板 · 第 3 板进料",
                "无在线测点",
                "无匹配设计温度",
            ],
        );
        assert!(!d.labels.contains("kW") && !d.labels.contains("310.000 K"));
        tower
            .column_design
            .as_mut()
            .unwrap()
            .thermo_revision
            .clear();
        check(&mut d, &tower, &["设计参数未知"]);
        assert!(!d.labels.contains("400.000 kPa"));
    }
}

#[cfg(feature = "gpu")]
#[test]
#[ignore = "requires Vulkan, CJK fonts and a fresh EXA_HOST_TEST_DIR"]
fn warnings_and_paused_pump() -> anyhow::Result<()> {
    let mut probe = pollster::block_on(crate::painter::Probe::isolated("fault"))?;
    let mut d = aimed();
    d.ctx = Context::default();
    theme::style(&d.ctx);
    theme::fonts::install_for_test(&d.ctx)?;
    critical(&mut d, WorldClock::default());
    d.world.flying = false;
    let n = &mut d.world.survival.as_mut().unwrap().needs;
    n.rest = None;
    n.wounds[0].bleeding = 2;
    n.wounds[0].damage = 20;
    let mut pump = measured(Kind::Pump, 0.);
    pump.reading.as_mut().unwrap().status = "暂停：供电不足。".into();
    let mut exchanger = thermal(Kind::HeatExchanger);
    exchanger.reading.as_mut().unwrap().status = "暂停：热过程故障".into();
    shift(&mut d, Edge::Press);
    d.dpi = 1.25;
    d.pixels = [430, 370];
    for (device, shot, readings) in [
        (pump, "narrow", &["供电不足", "液压功率 未测"][..]),
        (
            exchanger,
            "heat",
            &["热过程故障", "传入A 侧 未测", "热控设定"][..],
        ),
    ] {
        install(&mut d, &device);
        let mut full = FullOutput::default();
        let _ = d.layout(vec![], None, |out| {
            for name in readings.iter().copied().chain([
                "生命垂危",
                "饱食 0%",
                "失温 · 5 秒后扣血",
                "脱水且饥饿",
                "流血 ·",
            ]) {
                assert!(visible(out, name).bottom() < 370. / (2. * out.pixels_per_point) - 12.);
            }
            visible(out, "E 查看设备");
            full = out.clone();
        });
        probe.capture(
            &d.ctx,
            &mut full,
            shot,
            d.pixels,
            wgpu::TextureFormat::Rgba8UnormSrgb,
        )?;
    }
    Ok(())
}
