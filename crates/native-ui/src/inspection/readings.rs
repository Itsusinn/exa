use super::{diagram, model::Change, theme, Feedback, Kind, Mode, Port, ThermalSettings, View};
use egui::{Color32, RichText, Ui};
use exa_protocol::{ControlState, ReadingQuality, UtilityInventory};

pub(super) const HOT: Color32 = Color32::from_rgb(238, 160, 101);
pub(super) const COLD: Color32 = Color32::from_rgb(128, 189, 235);
const MISSING: &str = "未测";

/// Preserve small values and reverse flows. Check finiteness after conversion and omit units for missing readings.
pub(crate) fn value(number: Option<f64>, unit: &str, signed: bool) -> String {
    let Some(n) = number.filter(|n| n.is_finite()) else {
        return MISSING.into();
    };
    let n = if n == 0. { 0. } else { n };
    let sign = if n < 0. {
        "−"
    } else if signed && n > 0. {
        "+"
    } else {
        ""
    };
    let magnitude = n.abs();
    let digits = if magnitude > 0. && magnitude < 0.0005 {
        "<0.0005".to_owned()
    } else {
        format!("{magnitude:.3}")
    };
    format!("{sign}{digits} {unit}")
}

pub(crate) fn flow(n: Option<f64>) -> String {
    value(n.map(|v| v * 1000.), "L/s", true)
}

pub(crate) fn kelvin(n: Option<f64>) -> String {
    value(n.filter(|v| *v >= 0.), "K", false)
}

pub(crate) fn pressure(pa: Option<f64>) -> String {
    value(pa.map(|p| p / 1000.), "kPa", false)
}

pub(crate) fn litres(m3: f64) -> String {
    value(Some(m3 * 1000.), "L", false)
}

pub(super) fn liquid((n, capacity): (f64, f64)) -> String {
    let percent = value(Some(n / capacity * 100.), "%", false);
    format!("{percent}　{} / {}", litres(n), litres(capacity))
}

pub(crate) fn setting(s: &ThermalSettings) -> String {
    match s.mode {
        Mode::Off => "关闭".into(),
        Mode::Manual => format!("手动 {}%", s.duty_fraction * 100.),
        Mode::OutletTemperature => format!("目标温度 {} K", s.target_temperature_k),
    }
}

pub(crate) fn switch(on: bool) -> &'static str {
    if on {
        "开启"
    } else {
        "关闭"
    }
}

pub(super) fn feedback(f: &Feedback) -> Option<(Color32, String)> {
    let (color, text, change) = match f {
        Feedback::Idle => return None,
        Feedback::Sent(c) => (theme::ACCENT, "已发送，等待权威回读", c),
        Feedback::Confirmed(c) => (theme::GOOD, "后续修订的目标字段吻合，无法判定操作者", c),
        Feedback::Conflict(c) => (theme::DANGER, "设备已更新，字段冲突，可能有其他人操作", c),
        Feedback::Unconfirmed(c) => (theme::DANGER, "超过 2 秒仍未确认，请核对现值", c),
    };
    let goal = match change {
        Change::Pump(v) => format!("泵{}", switch(*v)),
        Change::Reverse(v) => if *v { "泵反向" } else { "泵正向" }.into(),
        Change::Valve(v) => format!("阀开度 {}%", v * 100.),
        Change::Thermal(s) => format!("热控{}", setting(s)),
        Change::Unit(v) => format!("单元许可{}", switch(*v)),
    };
    Some((color, format!("{text}　·　{goal}")))
}

fn face(p: &Port) -> &'static str {
    direction(p.normal)
}

pub(crate) fn direction(normal: [i32; 3]) -> &'static str {
    match normal {
        [-1, 0, 0] => "−X",
        [1, 0, 0] => "+X",
        [0, -1, 0] => "−Y",
        [0, 1, 0] => "+Y",
        [0, 0, -1] => "−Z",
        [0, 0, 1] => "+Z",
        _ => "方向未知",
    }
}

fn summary(v: &View<'_>) -> String {
    let d = v.device;
    let m = &v.meters;
    match d.kind {
        Kind::Tank | Kind::Vessel | Kind::Reboiler => {
            format!(
                "液量　{}",
                m.liquid_m3.map_or_else(|| MISSING.into(), liquid)
            )
        }
        Kind::Pipe | Kind::Pump | Kind::Valve => format!("实测流量　{}", flow(m.flow_m3_s)),
        Kind::Column | Kind::RefluxColumn => d.column_design.as_ref().map_or_else(
            || "设计参数未知".into(),
            |c| format!("{} 板　·　第 {} 板进料", c.spec.trays, c.spec.feed_tray),
        ),
        Kind::Condenser | Kind::HeatExchanger => {
            let channel = if d.kind == Kind::Condenser {
                "工艺侧"
            } else {
                "A 侧"
            };
            format!(
                "传入{channel}　{}",
                value(m.thermal.map(|t| t.heat_w / 1000.), "kW", true)
            )
        }
        Kind::PipeRack if v.supported => "正在承托管道，先拆管后拆架".into(),
        Kind::PipeRack => "管架空闲，可承托一根水平管".into(),
        Kind::Tee => format!("一入两出液体分流　姿态 {} / 12", d.axis + 1),
        Kind::Cable | Kind::WaterIntake | Kind::Generator | Kind::WaterPurifier => {
            utility_summary(d)
        }
    }
}

pub(crate) fn utility_summary(d: &exa_protocol::Equipment) -> String {
    match d.kind {
        Kind::Cable => "电力线路".into(),
        Kind::WaterIntake => "原水采集".into(),
        Kind::Generator => match d.utility {
            Some(UtilityInventory::Fuel(0)) => "燃料余量　0 J".into(),
            Some(UtilityInventory::Fuel(n)) if n < 1000 => format!("燃料余量　{n} mJ"),
            Some(UtilityInventory::Fuel(n)) if n >= 1_000_000 => {
                format!("燃料余量　{} kJ", n as f64 / 1_000_000.)
            }
            Some(UtilityInventory::Fuel(n)) => format!("燃料余量　{} J", n as f64 / 1000.),
            _ => "燃料余量未知".into(),
        },
        Kind::WaterPurifier => match d.utility {
            Some(UtilityInventory::DrinkingWater(n)) => format!("饮用水　可取 {n} 份"),
            _ => "饮用水份数未知".into(),
        },
        _ => unreachable!(),
    }
}

fn metrics(ui: &mut Ui, v: &View<'_>) {
    let d = v.device;
    let m = &v.meters;
    ui.label(RichText::new(summary(v)).font(theme::display(18.)));
    if let Some(capacity) = m.design_capacity_m3 {
        ui.label(format!("设计容量　{}", litres(capacity)));
        ui.label(format!("净流入　{}", flow(m.flow_m3_s)));
    }
    if m.design_capacity_m3.is_some() || matches!(d.kind, Kind::Pump | Kind::Valve | Kind::Pipe) {
        let pressure = pressure(m.pressure_pa);
        ui.label(format!(
            "绝压　{pressure}　温度　{}",
            kelvin(m.temperature_k)
        ));
    }
    let setting = match d.kind {
        Kind::Pump => {
            let direction = v.ports.iter().find(|p| p.id == u8::from(!d.pump_reversed));
            format!(
                "设定{}　泵向 {}",
                switch(d.enabled),
                direction.map_or("未知", face)
            )
        }
        Kind::Valve => format!("设定开度 {}%", d.opening * 100.),
        Kind::Pipe => format!(
            "接头　{}",
            v.ports.iter().map(face).collect::<Vec<_>>().join(" ↔ ")
        ),
        Kind::Generator | Kind::WaterIntake | Kind::WaterPurifier => {
            format!("设定{}", switch(d.enabled))
        }
        _ => String::new(),
    };
    if !setting.is_empty() {
        ui.colored_label(theme::ACCENT, setting);
    }
}

pub(crate) fn channels(kind: Kind) -> [(&'static str, Color32); 2] {
    match kind {
        Kind::HeatExchanger => [("A 侧", HOT), ("B 侧", COLD)],
        Kind::Reboiler => [("持液", theme::GOOD), ("热水", HOT)],
        _ => [("工艺侧", theme::GOOD), ("冷却水", COLD)],
    }
}

fn thermal(ui: &mut Ui, v: &View<'_>) {
    let kind = v.device.kind;
    if let Some(s) = &v.device.thermal {
        ui.colored_label(theme::ACCENT, format!("当前热控　{}", setting(s)));
    }
    let Some(t) = v.meters.thermal else {
        if kind.has_thermal_control() || kind == Kind::Vessel {
            ui.colored_label(theme::MUTED, "热过程未测");
        }
        return;
    };
    if kind.has_thermal_control() {
        let (color, state) = match t.control_state {
            ControlState::Off => (theme::MUTED, "热控关闭"),
            ControlState::Manual => (theme::PAPER, "手动换热"),
            ControlState::Regulating => (theme::GOOD, "温度调节中"),
            ControlState::Limited => (theme::DANGER, "热控受限，未达到目标"),
        };
        ui.colored_label(color, state);
        if t.quality == ReadingQuality::NoFlow {
            ui.colored_label(theme::ACCENT, "换热流量不足，分侧查看实测值。");
        }
        for (i, (name, tint)) in channels(kind).into_iter().enumerate() {
            let rate = flow(Some(t.flow_m3_s[i]));
            let input = kelvin(t.inlet_temperature_k[i]);
            let output = kelvin(t.outlet_temperature_k[i]);
            if kind == Kind::Reboiler && i == 0 {
                let heat = value(Some(t.heat_w / 1000.), "kW", true);
                ui.colored_label(
                    tint,
                    format!("传入持液 {heat}　持液温度 {output}　净流入 {rate}"),
                );
            } else {
                ui.colored_label(
                    tint,
                    format!("{name}　{rate}　入口 {input} → 出口 {output}"),
                );
            }
        }
    }
    if matches!(kind, Kind::Vessel | Kind::Condenser | Kind::Reboiler) {
        let label = if kind == Kind::Condenser {
            "工艺出口"
        } else {
            ""
        };
        let fraction = value(t.vapor_fraction.map(|f| f * 100.), "%", false);
        ui.label(format!("{label}气相摩尔分率　{fraction}"));
    }
}

pub(crate) fn status(kind: Kind, raw: &str) -> &str {
    match raw {
        "" if kind == Kind::PipeRack => "结构件，不参与输送",
        "" if kind == Kind::Cable => "供电状态未测",
        "" => "暂无运行读数",
        "flowing" | "idle" if matches!(kind, Kind::HeatExchanger | Kind::Condenser) => {
            "双流道独立计量"
        }
        "flowing" => "输送中",
        "idle" => "静止",
        "closed" => "已隔离",
        "disconnected" => "未连通",
        other => other,
    }
}

pub(super) fn dashboard(ui: &mut Ui, v: &View<'_>) {
    let d = v.device;
    let status = status(d.kind, v.meters.status);
    if d.kind.is_column() {
        ui.colored_label(
            theme::ACCENT,
            "规划塔　·　未运行　·　工艺未经验证，接塔管组暂停。",
        );
    }
    if d.kind.is_process_unit() {
        let text = if d.unit_enabled {
            "单元许可开启"
        } else {
            "单元已停用，保留现有物料"
        };
        ui.colored_label(theme::ACCENT, text);
    }
    if matches!(
        v.meters.status,
        "" | "flowing" | "idle" | "closed" | "disconnected"
    ) || d.kind.is_utility()
    {
        ui.label(status);
    } else {
        ui.colored_label(theme::DANGER, status);
    }
    if ui.available_width() >= 400. {
        ui.horizontal(|ui| {
            diagram::draw(ui, v);
            ui.vertical(|ui| metrics(ui, v));
        });
    } else {
        diagram::draw(ui, v);
        metrics(ui, v);
    }
    thermal(ui, v);
    if !v.ports.is_empty() {
        let ends: Vec<_> = v
            .ports
            .iter()
            .map(|p| {
                let label = p.role.unwrap_or_else(|| {
                    if d.kind == Kind::HeatExchanger {
                        if p.circuit == 0 {
                            "A 侧"
                        } else {
                            "B 侧"
                        }
                    } else {
                        ""
                    }
                });
                format!("{} {label} {}", p.id, face(p))
            })
            .collect();
        ui.colored_label(
            theme::MUTED,
            format!("端口定义（不表示已接通）　{}", ends.join("　/　")),
        );
    }
}

pub(super) fn details(ui: &mut Ui, v: &View<'_>) {
    let d = v.device;
    let [x, y, z] = d.size();
    ui.label(format!("位置 {:?}　尺寸 {x} × {y} × {z} m", d.origin));
    let note = match d.kind {
        Kind::Tank => "开口水罐，单液态水模型。",
        Kind::Vessel => "密闭罐，PR78 正丁烷 / 正戊烷。",
        Kind::Pump => "生存需供电，沙盒使用测试动力。关闭时隔离流路。",
        Kind::HeatExchanger => "橙色 A 侧和蓝色 B 侧只交换热量。",
        Kind::Condenser => "不持液，工艺出口可能部分冷凝。",
        Kind::Reboiler => "真实持液，液体口只出液，顶部口只出气，热水与烃不串料。",
        Kind::Tee => "仅支持单入口、双出口液体分流。",
        _ => "",
    };
    if !note.is_empty() {
        ui.label(note);
    }
    if d.kind.is_process_unit() {
        ui.label("独立单元试验需先启用。连接蒸馏塔时整组暂停。");
    }
    if let Some(c) = &d.column_design {
        let s = &c.spec;
        ui.label(format!(
            "塔径 {} m　设计进料 {} mol/s　正丁烷摩尔分率 {}　{} K　{} kPa　回流比 {}　馏出比例 {}",
            c.diameter,
            s.feed_mol_s,
            s.butane_fraction,
            s.feed_temperature_k,
            s.pressure_pa / 1000.,
            s.reflux_ratio,
            s.distillate_fraction
        ));
    }
    if let Some(k) = v.meters.temperature_k {
        ui.label(format!("温度 {:.2} °C", k - 273.15));
    }
    if !v.supported {
        ui.label(if d.is_empty() {
            "库存为空，可拆除回收"
        } else {
            "含有物料，禁止拆除"
        });
    }
    for a in &d.contents {
        let name = material(&a.material)
            .map(str::to_owned)
            .unwrap_or_else(|| format!("未知物料 {}", a.material));
        ui.label(format!("{name}　{}", value(Some(a.moles), "mol", false)));
    }
    if !d.contents.is_empty() {
        ui.label(format!(
            "内能　{}",
            value(Some(d.internal_energy_j), "J", false)
        ));
    }
    if let Some(t) = v.meters.thermal {
        ui.label(format!("热过程采样步　{}", t.sampled_at_tick));
        if t.vapor_fraction.is_some() && matches!(d.kind, Kind::Reboiler | Kind::Vessel) {
            for (i, name) in ["正丁烷", "正戊烷"].into_iter().enumerate() {
                let liquid = value(Some(t.liquid_moles[i]), "mol", false);
                let gas = value(Some(t.vapor_moles[i]), "mol", false);
                ui.label(format!("{name}　液相 {liquid}　气相 {gas}"));
            }
        }
    }
}

pub(crate) fn material(key: &str) -> Option<&'static str> {
    match key {
        "icheme:water" => Some("水"),
        "icheme:n_butane" => Some("正丁烷"),
        "icheme:n_pentane" => Some("正戊烷"),
        _ => None,
    }
}
