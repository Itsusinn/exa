use super::*;
use exa_client_runtime::inspection::Instruments;
use exa_protocol::{Equipment, EquipmentKind as K};
use Role::*;
const STEEL: u32 = 0x889499;
const GOLD: u32 = 0xefc374;
const WHITE: u32 = 0xeef4ed;
const LIVE: u32 = 0x86e0b5;

struct Panel<'a> {
    out: &'a mut Visual,
    m: &'a Mount,
}
impl Panel<'_> {
    fn block(&mut self, at: Vec3, size: Vec3, color: u32) {
        self.out.add(
            Group::Instrument,
            Mesh::Block,
            self.m.position + self.m.basis * at,
            self.m.basis * Mat3::from_diagonal(size),
            paint(color),
            if color == STEEL { 0. } else { 1. },
        );
    }
    fn label(&mut self, role: Role, y: f32, height: f32, color: u32, text: String) {
        self.out.labels.push(Label {
            role,
            offset: self.m.position + self.m.basis * v(0., y, 0.0015),
            basis: self.m.basis,
            height,
            max_width: 0.31,
            color: paint(color),
            text,
        });
    }
    fn track(&mut self, y: f32, color: u32, fraction: f64) {
        self.block(v(0., y, 0.0012), v(0.30, 0.012, 0.001), STEEL);
        let width = 0.30 * fraction as f32;
        // Keep tiny readings as text to avoid singular scaling matrices.
        if width >= f32::EPSILON {
            self.block(
                v((width - 0.30) * 0.5, y, 0.0024),
                v(width, 0.012, 0.001),
                color,
            );
        }
    }

    fn tank(&mut self, kind: K, r: Instruments<'_>, missing: &str) {
        let mut amount = String::new();
        let mut fraction = 0.;
        let quantity = if let Some((vol, cap)) = r.liquid_m3 {
            let vol = vol.abs();
            fraction = vol / cap;
            amount = if kind == K::Tank && vol > 0. && vol < 0.01 {
                format!("{} L / {cap:.3} m³", small(vol * 1000.))
            } else {
                format!("{vol:.3} / {cap:.3} m³")
            };
            let percent = fraction * 100.;
            if kind == K::Tank && percent > 0. && percent < 0.1 {
                format!("{}%", small(percent))
            } else {
                format!("{percent:.1}%")
            }
        } else {
            missing.into()
        };
        self.label(Quantity, 0.129, 0.043, WHITE, format!("液量  {quantity}"));
        self.label(Volume, 0.068, 0.032, WHITE, amount);
        self.track(0.012, LIVE, fraction);
        let mut legend = String::new();
        let mut ratio = 0.;
        let value = if let Some(pa) = r.pressure_pa {
            let kpa = pa / 1000.;
            // This scale is for display only and conveys no design pressure.
            let mut ceiling = 100.;
            while ceiling < kpa {
                ceiling *= 2.;
            }
            ratio = kpa / ceiling;
            legend = format!("显示 0–{ceiling:.0} kPa");
            format!("{kpa:.2} kPa")
        } else {
            missing.into()
        };
        self.label(Pressure, -0.084, 0.04, WHITE, format!("绝压  {value}"));
        self.label(Range, -0.153, 0.031, GOLD, legend);
        self.track(-0.207, GOLD, ratio);
    }

    fn inline(&mut self, d: &Equipment, r: Instruments<'_>, missing: &str) {
        let (setting, text) = if d.kind == K::Pump {
            if d.enabled {
                (1., "已启用".into())
            } else {
                (0., "已关闭".into())
            }
        } else if (0.0..=1.0).contains(&d.opening) {
            (d.opening, format!("开度  {:.1}%", d.opening * 100.))
        } else {
            (0., "设置未知".into())
        };
        self.label(Control, 0.005, 0.037, WHITE, text);
        self.track(-0.088, GOLD, setting);
        let (color, flow) = match r.flow_m3_s {
            None => (WHITE, missing.into()),
            Some(0.) => (WHITE, "无流量".into()),
            Some(f) => {
                let rate = f * 1000.;
                let text = if rate.abs() < 0.0005 {
                    format!("{}<0.0005 L/s", if f > 0. { "+" } else { "−" })
                } else {
                    format!("{rate:+.3} L/s")
                };
                (LIVE, text)
            }
        };
        self.label(Flow, -0.049, 0.036, color, flow);
    }
}

fn small(value: f64) -> String {
    if value < 0.001 {
        "<0.001".into()
    } else {
        format!("{value:.3}")
            .trim_end_matches('0')
            .trim_end_matches('.')
            .into()
    }
}

pub(super) fn draw(out: &mut Visual, m: &Mount, d: &Equipment, r: Instruments<'_>) -> Result<()> {
    let tag = match d.kind {
        K::Tank => "TK  常压罐",
        K::Vessel => "V  密闭罐",
        K::Pump => "P  输送泵",
        K::Valve => "FV  调节阀",
        K::Column => "T  规划塔",
        K::RefluxColumn => "TR  规划回流塔",
        K::HeatExchanger => "E  双流换热器",
        K::Condenser => "C  冷凝器",
        K::Reboiler => "RB  再沸器",
        _ => anyhow::bail!("device does not match meter mount"),
    };
    let mut p = Panel { out, m };
    let reach = m.shoe_depth;
    if reach > 0. {
        p.block(v(0., 0., -reach * 0.5), v(0.09, 0.055, reach), STEEL);
    }
    let tank = matches!(d.kind, K::Tank | K::Vessel);
    let inline = matches!(d.kind, K::Pump | K::Valve);
    let h = if tank {
        0.51
    } else if inline {
        0.22
    } else {
        0.105
    };
    let depth = if inline { 0.004 } else { 0.012 };
    p.block(v(0., 0., -depth * 0.5), v(0.35, h, depth), STEEL);
    p.block(Vec3::ZERO, v(0.338, h - 0.012, 0.001), 0x152026);
    p.label(
        Tag,
        h * 0.5 - 0.05,
        0.043,
        GOLD,
        format!("{tag}  #{}", d.id),
    );
    let missing = if r.status.starts_with("暂停") {
        "已暂停"
    } else {
        "无读数"
    };
    if tank {
        p.tank(d.kind, r, missing);
    } else if inline {
        p.inline(d, r, missing);
    }
    Ok(())
}
