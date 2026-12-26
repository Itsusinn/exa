//! Short, read-only instrument rows for the currently published device.
use super::{reading, Color32, Frame, Rect, Ui, View, ACCENT, DANGER, GOOD, MUTED, PAPER};
use crate::inspection::readings::{
    channels, direction, flow, kelvin, litres, material, pressure, setting, status, switch,
    utility_summary, value,
};
use exa_client_runtime::{
    industry::equipment_ports,
    inspection::{pump_hydraulic_power_w, supporting_pipe, Instruments, PUMP_PRESSURE_PA},
    utility::Meters,
};
use exa_protocol::{ControlState, Equipment, EquipmentKind as Kind, ReadingQuality};

pub(super) struct Readout<'a> {
    pub icon: &'static str,
    state: &'a str,
    tint: Color32,
    summary: String,
    details: Vec<String>,
    offer_shift: bool,
}

fn environment(m: &Instruments<'_>) -> String {
    let pressure = pressure(m.pressure_pa);
    format!("温度 {} · 绝压 {pressure}", kelvin(m.temperature_k))
}

fn tank(d: &Equipment, m: &Instruments<'_>, details: &mut Vec<String>, expanded: bool) -> String {
    let medium = if d.contents.is_empty() {
        "空罐".to_owned()
    } else {
        d.contents
            .iter()
            .map(|a| material(&a.material).unwrap_or("未知物料"))
            .collect::<Vec<_>>()
            .join("、")
    };
    let level = value(m.liquid_m3.map(|(n, c)| n / c * 100.), "%", false);
    if expanded {
        details.push(match m.liquid_m3 {
            Some((n, c)) => format!("液量 {} / {}", litres(n), litres(c)),
            None => format!(
                "液量未测 · 设计容量 {}",
                m.design_capacity_m3.map_or_else(|| "未知".into(), litres)
            ),
        });
        details.push(environment(m));
        format!("{medium} · 液位 {level} · 净流入 {}", flow(m.flow_m3_s))
    } else {
        format!("{medium} · 液位 {level}")
    }
}

fn inline(d: &Equipment, m: &Instruments<'_>, details: &mut Vec<String>, expanded: bool) -> String {
    let ports = equipment_ports(d);
    let face = |id| {
        ports
            .iter()
            .find(|p| p.id == id)
            .map_or("未知", |p| direction(p.normal))
    };
    let (a, b) = (face(0), face(1));
    let rate = flow(m.flow_m3_s);
    let path = match m.flow_m3_s {
        None => "未测".to_owned(),
        Some(0.) => "无流".to_owned(),
        Some(q) if q < 0. => format!("{b} → {a}"),
        Some(_) => format!("{a} → {b}"),
    };
    if d.kind == Kind::Pump {
        let (orientation, outlet) = if d.pump_reversed {
            ("反向", a)
        } else {
            ("正向", b)
        };
        if expanded {
            let pressure = pressure(m.pressure_pa);
            details.push(format!("实际流向 {path} · 绝压 {pressure}"));
            let power = value(pump_hydraulic_power_w(d), "W", false);
            let rise = PUMP_PRESSURE_PA / 1000.;
            details.push(format!("模型压升 {rise} kPa · 推算液压功率 {power}"));
        }
        return format!(
            "设定{} · {orientation} {outlet} · 流量 {rate}",
            switch(d.enabled)
        );
    }
    let label = if d.kind == Kind::Valve {
        format!("开度 {}%", d.opening * 100.)
    } else if d.pipe_ends.is_some_and(|[a, b]| a / 2 != b / 2) {
        "弯管".into()
    } else {
        "直管".into()
    };
    if expanded {
        details.push(format!("端口 0 {a} · 端口 1 {b}"));
        details.push(environment(m));
    }
    if m.flow_m3_s.is_none() {
        format!("{label} · 流量与流向未测")
    } else {
        format!("{label} · {path} · {rate}")
    }
}

fn column(d: &Equipment, view: &View<'_>, details: &mut Vec<String>) -> String {
    let Some(c) = d.column_design.as_ref().filter(|c| c.valid()) else {
        return "设计参数未知 · 无在线测点".into();
    };
    if view.details {
        if let Some(t) = view.temperatures.filter(|t| t.matches(c)) {
            details.push(format!(
                "设计值 · 顶板 {} · 底板 {}",
                kelvin(Some(t.top_tray_k)),
                kelvin(Some(t.bottom_tray_k))
            ));
            details.push(format!(
                "再沸器设计值 {} · 无在线测点",
                kelvin(Some(t.reboiler_k))
            ));
        } else {
            details.push(format!(
                "塔径 {} m · 无在线测点 · 无匹配设计温度",
                c.diameter
            ));
        }
    }
    let s = &c.spec;
    format!(
        "设计压力 {} · {} 板 · 第 {} 板进料",
        pressure(Some(s.pressure_pa)),
        s.trays,
        s.feed_tray
    )
}

fn thermal(
    d: &Equipment,
    m: &Instruments<'_>,
    details: &mut Vec<String>,
    expanded: bool,
) -> String {
    let [(first, _), (second, _)] = channels(d.kind);
    let heat = value(m.thermal.map(|t| t.heat_w / 1000.), "kW", true);
    if expanded {
        for (i, name) in [first, second].into_iter().enumerate() {
            let rate = m.thermal.map(|t| t.flow_m3_s[i]);
            let output = kelvin(m.thermal.and_then(|t| t.outlet_temperature_k[i]));
            if d.kind == Kind::Reboiler && i == 0 {
                details.push(format!("持液温度 {output} · 净流入 {}", flow(rate)));
                continue;
            }
            let input = kelvin(m.thermal.and_then(|t| t.inlet_temperature_k[i]));
            let direction = match rate {
                Some(0.) => "无流 ",
                Some(q) if q < 0. => "反向 ",
                _ => "",
            };
            details.push(format!(
                "{name} {direction}{} · 进 {input} → 出 {output}",
                flow(rate)
            ));
        }
        let control = d
            .thermal
            .as_ref()
            .filter(|s| s.valid())
            .map_or_else(|| "未知".into(), setting);
        let extra = match d.kind {
            Kind::Reboiler => {
                let volume = m
                    .liquid_m3
                    .map_or_else(|| "未测".into(), |(v, _)| litres(v));
                format!("液量 {volume}")
            }
            Kind::Condenser => {
                let fraction = value(
                    m.thermal.and_then(|t| t.vapor_fraction).map(|f| f * 100.),
                    "%",
                    false,
                );
                format!("工艺出口气相摩尔分率 {fraction}")
            }
            _ => "两侧仅交换热量".into(),
        };
        details.push(format!("热控设定 {control} · {extra}"));
    }
    let mut summary = format!("传入{first} {heat}");
    if let Some(t) = m.thermal {
        let path = if t.heat_w > 0. {
            format!("{second} → {first}")
        } else if t.heat_w < 0. {
            format!("{first} → {second}")
        } else {
            "无换热".into()
        };
        summary.push_str(&format!(" · {path}"));
    }
    if d.kind.is_process_unit() {
        summary.push_str(if d.unit_enabled {
            " · 许可开"
        } else {
            " · 许可关"
        });
    }
    summary
}

impl<'a> Readout<'a> {
    pub fn new(frame: &Frame<'_>, d: &'a Equipment, view: &View<'_>) -> Self {
        let expanded = view.details;
        let m = Instruments::read(d);
        let mut details = Vec::new();
        let mut state = status(d.kind, m.status);
        let mut tint = match m.status {
            "flowing" | "取水中" | "净水中" => GOOD,
            "" | "idle" => MUTED,
            "closed" | "disconnected" => ACCENT,
            _ => DANGER,
        };
        // Keep long diagnostics on the E page. Never replace a pause with an idle reading.
        if state.chars().count() > 12 || state.contains(['\n', '\r']) {
            state = if state.starts_with("暂停") {
                "暂停 · 详见检查页"
            } else {
                "详见检查页"
            };
        }
        let summary = match d.kind {
            Kind::Tank | Kind::Vessel => tank(d, &m, &mut details, expanded),
            Kind::Pipe | Kind::Pump | Kind::Valve => inline(d, &m, &mut details, expanded),
            Kind::Tee => {
                if expanded {
                    let ports = equipment_ports(d);
                    let faces = ports
                        .iter()
                        .map(|p| direction(p.normal))
                        .collect::<Vec<_>>();
                    details.push(format!(
                        "主管 {}、{} · 支口 {}",
                        faces[0], faces[1], faces[2]
                    ));
                    let pressure = pressure(m.pressure_pa);
                    details.push(format!("绝压 {pressure} · 各口流向未测"));
                }
                let total = value(m.tee_throughput_m3_s.map(|q| q * 1000.), "L/s", false);
                format!("许可{} · 总流量 {total}", switch(d.unit_enabled))
            }
            Kind::PipeRack => {
                let supported = supporting_pipe(frame.world, d);
                if expanded {
                    let axis = if d.axis == 0 { "X" } else { "Z" };
                    let note = if supported {
                        "先拆管后拆架"
                    } else {
                        "可承托一根水平管"
                    };
                    details.push(format!("{axis} 轴 · {note}"));
                }
                if supported {
                    "正在承托管道"
                } else {
                    "管架空闲"
                }
                .into()
            }
            Kind::Cable | Kind::Generator | Kind::WaterIntake | Kind::WaterPurifier => {
                if expanded {
                    let faces = Meters::wire_faces(frame.world, d);
                    details.push(format!("近区接线面　{}", crate::utility::directions(faces)));
                }
                let label = utility_summary(d);
                if d.kind == Kind::Cable {
                    label
                } else {
                    format!("设定{} · {label}", switch(d.enabled))
                }
            }
            Kind::Column | Kind::RefluxColumn => {
                state = "规划塔 · 未投运";
                tint = MUTED;
                column(d, view, &mut details)
            }
            Kind::HeatExchanger | Kind::Condenser | Kind::Reboiler => {
                if matches!(m.status, "flowing" | "idle") {
                    (state, tint) = match m.thermal {
                        None if d.reading.as_ref().is_some_and(|r| !r.valid()) => {
                            ("读数异常", DANGER)
                        }
                        None => ("热过程未测", MUTED),
                        Some(t) if t.quality == ReadingQuality::NoFlow => ("换热流量不足", ACCENT),
                        Some(t) => match t.control_state {
                            ControlState::Off => ("热控关闭", MUTED),
                            ControlState::Manual => ("手动换热", PAPER),
                            ControlState::Regulating => ("温度调节中", GOOD),
                            ControlState::Limited => ("热控受限", DANGER),
                        },
                    };
                }
                thermal(d, &m, &mut details, expanded)
            }
        };
        Self {
            icon: d.kind.item_id(),
            state,
            tint,
            summary,
            details,
            offer_shift: !expanded,
        }
    }

    pub fn size(&self, area: Rect, compact: bool) -> (f32, f32) {
        let width = 324_f32.min(area.width());
        let rows = (2 + self.details.len()) as f32;
        let height = if compact {
            (rows * 13.5 + 4.).min(area.height() * 0.21)
        } else {
            rows * 21. + 6.
        };
        (width, height)
    }

    pub fn paint(&self, ui: &Ui, text: Rect, name: &str) {
        let h = text.height() / (2 + self.details.len()) as f32;
        let row = |i: usize| {
            Rect::from_min_size(
                text.min + egui::vec2(0., i as f32 * h),
                egui::vec2(text.width(), h),
            )
        };
        let mut header = row(0);
        if self.offer_shift {
            let (rest, shift) = header.split_left_right_at_fraction(0.74);
            reading(ui, shift, "Shift 详情", MUTED, 13.);
            header = rest;
        }
        let (title, status) = header.split_left_right_at_fraction(0.43);
        reading(ui, title, name, PAPER, 18.);
        reading(ui, status, self.state, self.tint, 15.);
        reading(ui, row(1), &self.summary, ACCENT, 15.);
        for (i, line) in self.details.iter().enumerate() {
            reading(ui, row(2 + i), line, PAPER, 14.);
        }
    }
}
