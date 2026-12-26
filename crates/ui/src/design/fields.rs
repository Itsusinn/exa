//! Retain decimal text while editing. Send only complete valid structures to Controller.
use exa_protocol::ColumnDesign;

#[derive(Clone, Debug, PartialEq)]
pub(super) struct Fields(pub [String; 9]);

pub(super) const LABELS: [&str; 9] = [
    "理想板数　2–12",
    "进料板",
    "压力　100–2000 kPa",
    "流量　0.001–1000 mol/s",
    "正丁烷摩尔分率　0.01–0.99",
    "温度　293.15–400 K",
    "回流比　0.05–20",
    "馏出 / 进料　0.01–0.99",
    "建造塔径　2–6 m",
];

fn number(text: &str) -> Option<f64> {
    if text.ends_with('.') {
        return None;
    }
    text.parse::<f64>().ok().filter(|v| v.is_finite())
}

impl From<&ColumnDesign> for Fields {
    fn from(d: &ColumnDesign) -> Self {
        let s = &d.spec;
        Self([
            s.trays.to_string(),
            s.feed_tray.to_string(),
            (s.pressure_pa / 1000.).to_string(),
            s.feed_mol_s.to_string(),
            s.butane_fraction.to_string(),
            s.feed_temperature_k.to_string(),
            s.reflux_ratio.to_string(),
            s.distillate_fraction.to_string(),
            d.diameter.to_string(),
        ])
    }
}

impl Fields {
    pub fn link_feed(&mut self) {
        if let (Ok(n @ 2..=12), Ok(feed)) = (self.0[0].parse::<u8>(), self.0[1].parse::<u8>()) {
            if feed > n {
                self.0[1] = n.to_string();
            }
        }
    }

    pub fn read(&self, base: &ColumnDesign) -> Option<ColumnDesign> {
        let t = &self.0;
        let mut d = base.clone();
        let s = &mut d.spec;
        s.trays = t[0].parse().ok()?;
        s.feed_tray = t[1].parse().ok()?;
        // Avoid a kPa round trip for unchanged Pa values. Show shortest round-trip decimals for other f64 values.
        let kpa = number(&t[2])?;
        if kpa != s.pressure_pa / 1000. {
            s.pressure_pa = kpa * 1000.;
        }
        s.feed_mol_s = number(&t[3])?;
        s.butane_fraction = number(&t[4])?;
        s.feed_temperature_k = number(&t[5])?;
        s.reflux_ratio = number(&t[6])?;
        s.distillate_fraction = number(&t[7])?;
        d.diameter = t[8].parse().ok()?;
        d.valid().then_some(d)
    }

    pub fn step(&self, i: usize, up: bool, base: &ColumnDesign) -> Option<Self> {
        // Apply common increments without snapping imported fractions to a grid.
        let scale = [1., 1., 1., 1000., 100., 20., 20., 100., 1.][i];
        let value = number(&self.0[i])?;
        let next = (value * scale + if up { 1. } else { -1. }) / scale;
        let mut fields = self.clone();
        fields.0[i] = next.to_string();
        if i == 0 {
            fields.link_feed();
        }
        fields.read(base)?;
        Some(fields)
    }
}
