use super::{Equipment, Inspection, Kind};
use exa_client_session::presentation;
use exa_protocol::{ReadingQuality, ThermalReading};

/// Ports describe geometry. Server connection checks determine actual connectivity.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Port {
    pub id: u8,
    pub circuit: u8,
    pub position: [f32; 3],
    pub normal: [i32; 3],
    pub role: Option<&'static str>,
}

/// Return measured values only. Preserve missing, fault and pause notices without substituting zero.
#[derive(Debug, PartialEq)]
pub struct Instruments<'a> {
    pub status: &'a str,
    pub temperature_k: Option<f64>,
    pub pressure_pa: Option<f64>,
    /// Storage uses net inflow. Two-port devices use the signed rate from port 0 to port 1.
    /// Read thermal streams separately so cancellation cannot look like stopped flow.
    pub flow_m3_s: Option<f64>,
    /// A tee reports total throughput without individual branch directions.
    pub tee_throughput_m3_s: Option<f64>,
    pub design_capacity_m3: Option<f64>,
    /// Liquid volume and capacity in cubic metres. Display small residuals in litres.
    pub liquid_m3: Option<(f64, f64)>,
    pub thermal: Option<&'a ThermalReading>,
}

impl<'a> Instruments<'a> {
    pub fn read(d: &'a Equipment) -> Self {
        let kind = d.kind;
        let status = d.reading.as_ref().map_or("", |r| r.status.as_str());
        let live = d.reading.as_ref().filter(|r| {
            !kind.is_utility()
                && !kind.is_planning()
                && kind != Kind::PipeRack
                && matches!(status, "idle" | "closed" | "flowing" | "disconnected")
                && r.valid()
        });
        let storage = matches!(kind, Kind::Tank | Kind::Vessel | Kind::Reboiler);
        let inline = matches!(kind, Kind::Pipe | Kind::Pump | Kind::Valve);
        Self {
            status,
            temperature_k: live.and_then(|r| r.temperature_k),
            pressure_pa: live.and_then(|r| r.pressure_pa),
            flow_m3_s: live.filter(|_| storage || inline).map(|r| r.flow_m3_s),
            tee_throughput_m3_s: live
                .filter(|r| kind == Kind::Tee && r.flow_m3_s >= 0.)
                .map(|r| r.flow_m3_s),
            design_capacity_m3: storage.then(|| presentation::process_capacity_m3(d)),
            liquid_m3: live
                .filter(|r| storage && r.capacity_m3 > 0. && r.volume_m3 <= r.capacity_m3)
                .map(|r| (r.volume_m3, r.capacity_m3)),
            thermal: live
                .and_then(|r| r.thermal.as_ref())
                .filter(|t| t.quality != ReadingQuality::Unavailable),
        }
    }
}

impl<'a> Inspection<'a> {
    pub fn instruments(&self) -> Instruments<'a> {
        Instruments::read(self.device)
    }

    pub fn ports(&self) -> impl Iterator<Item = Port> {
        let roles: &[&str] = match self.device.kind {
            Kind::Column => &["进料", "塔顶产品", "塔底产品"],
            Kind::RefluxColumn => &["进料", "塔顶蒸气", "塔底液", "回流入口", "再沸蒸气返回"],
            Kind::Condenser => &["蒸气入口", "工艺出口（可两相）", "冷却水入口", "冷却水出口"],
            Kind::Reboiler => &["液体入口", "液体出口", "蒸气出口", "热水入口", "热水出口"],
            Kind::Tee => &["主管负面", "主管正面", "支口"],
            _ => &[],
        };
        presentation::equipment_ports(self.device)
            .into_iter()
            .map(move |p| Port {
                id: p.id,
                circuit: p.circuit,
                position: p.position,
                normal: p.normal,
                role: roles.get(usize::from(p.id)).copied(),
            })
    }
}
