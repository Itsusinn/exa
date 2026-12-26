//! Sample every CPU frame, including hover, press, key and release frames.
use super::*;
use exa_client_runtime::{utility::UtilityStatus, Controller};

pub(super) const EPS: f64 = 1e-6;

#[derive(Clone, Copy)]
pub(super) struct Readings {
    pub left: f64,
    pub right: f64,
    pub enabled: bool,
    pub opening: f64,
    rates: [Option<f64>; 4],
    measured: bool,
}

impl Readings {
    pub fn read(g: &Controller) -> Result<Self> {
        let f = g.frame();
        let w = f.world;
        ensure!(
            f.flow == Flow::World
                && f.local_running
                && f.connected
                && !f.demo
                && !f.shutdown_pending
        );
        ensure!(
            w.ready && w.body.grounded && w.survival.is_none() && w.terrain.blocks.len() == 392
        );
        ensure!(station(g), "Not at the test stand");
        ensure!(
            matches!(g.utility_status(), UtilityStatus::Idle),
            "Survival request in sandbox"
        );
        let map = &w.terrain.equipment;
        ensure!(map.len() == 6);
        for (i, (kind, x)) in [
            ("exa:tank", -4),
            ("exa:pipe", -2),
            ("exa:pump", -1),
            ("exa:valve", 0),
            ("exa:pipe", 1),
            ("exa:tank", 2),
        ]
        .into_iter()
        .enumerate()
        {
            let id = i as u64 + 1;
            let d = map.get(&id).context("Missing flow device")?;
            ensure!(
                d.id == id
                    && d.kind.item_id() == kind
                    && d.origin == [x, 81, 16]
                    && d.axis == 0
                    && d.utility.is_none()
                    && !d.pump_reversed
                    && d.valid(),
                "Unexpected flow device #{id}"
            );
        }
        let tank = |id| -> Result<(f64, bool)> {
            let d = &map[&id];
            let liters = match d.contents.as_slice() {
                [] => 0.,
                [item] if item.material == "icheme:water" && item.moles > 0. => {
                    item.moles * 0.01801528
                }
                _ => anyhow::bail!("Unexpected inventory in tank #{id}"),
            };
            Ok((
                liters,
                d.reading
                    .as_ref()
                    .is_some_and(|r| (r.volume_m3 * 1000. - liters).abs() < EPS),
            ))
        };
        let (left, a) = tank(1)?;
        let (right, b) = tank(6)?;
        let rates = [1, 3, 4, 6].map(|id| {
            map[&id]
                .reading
                .as_ref()
                .map(|r| r.flow_m3_s)
                .map(|q| q * 1000.)
        });
        Ok(Self {
            left,
            right,
            enabled: map[&3].enabled,
            opening: map[&4].opening,
            rates,
            measured: a && b,
        })
    }

    pub fn stopped(&self) -> bool {
        self.measured && self.rates == [Some(0.); 4]
    }

    pub fn pumping(&self, before: Self, opening: f64) -> Option<f64> {
        let [Some(a), Some(pump), Some(valve), Some(b)] = self.rates else {
            return None;
        };
        (self.measured
            && self.enabled
            && self.opening == opening
            && pump > 0.
            && (pump - valve).abs() < EPS
            && (a + pump).abs() < EPS
            && (b - pump).abs() < EPS
            && before.left - self.left > 1.
            && self.right - before.right > 1.)
            .then_some(pump)
    }
}

pub(super) fn station(g: &Controller) -> bool {
    let [x, y, z] = g.frame().world.authoritative_body().position;
    (x + 0.5).hypot(z - 19.).hypot(y - 81.) < 0.05
}

pub(in super::super) struct Monitor {
    pub(super) total: f64,
    pub(super) pending: Option<f64>,
    pub(super) samples: usize,
}

impl Monitor {
    pub(super) fn new(total: f64) -> Self {
        Self {
            total,
            pending: None,
            samples: 0,
        }
    }
    fn check(&self, left: f64, right: f64) -> Result<()> {
        let matches = |amount: f64| (left + right - amount).abs() < EPS;
        ensure!(
            left >= 0.
                && right > left
                && (matches(self.total) || self.pending.is_some_and(matches)),
            "Unexpected water balance: {left:.6} L, {right:.6} L"
        );
        Ok(())
    }
    pub(in super::super) fn observe(&mut self, g: &Controller) -> Result<()> {
        let r = Readings::read(g)?;
        self.check(r.left, r.right)?;
        self.samples += 1;
        Ok(())
    }
}

#[test]
fn only_the_requested_exchange_can_change_the_total() -> Result<()> {
    let mut guard = Monitor::new(7000.);
    guard.check(2900., 4100.)?;
    ensure!(guard.check(0., 4100.).is_err());
    guard.pending = Some(4100.);
    guard.check(0., 4100.)?;
    guard.check(2900., 4100.)?;
    for pair in [
        [3000., 4100.],
        [0., 4099.],
        [3501., 3499.],
        [-1., 4101.],
        [f64::NAN, 4100.],
    ] {
        ensure!(guard.check(pair[0], pair[1]).is_err());
    }
    Ok(())
}

#[test]
fn flow_needs_both_tank_changes_and_four_consistent_meters() {
    let before = Readings {
        left: 3000.,
        right: 4300.,
        enabled: true,
        opening: 0.25,
        rates: [Some(-2.), Some(2.), Some(2.), Some(2.)],
        measured: true,
    };
    let after = Readings {
        left: 2998.,
        right: 4302.,
        ..before
    };
    assert_eq!(after.pumping(before, 0.25), Some(2.));
    assert_eq!(after.pumping(before, 0.5), None);
    assert_eq!(after.pumping(after, 0.25), None);
    for i in 0..4 {
        let mut bad = after;
        bad.rates[i] = None;
        assert_eq!(bad.pumping(before, 0.25), None);
        bad.rates[i] = Some(0.);
        assert_eq!(bad.pumping(before, 0.25), None);
    }
}
