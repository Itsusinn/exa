//! Run the sandbox water circuit against a copy of the two-client QUIC fixture.
mod balance;
mod fixture;
mod input;

use super::{Flow, Forbidden, Mode, Run};
use crate::check::station::operation::record::seconds;
use anyhow::{ensure, Context, Result};
pub(super) use balance::Monitor;
use balance::{Readings, EPS};
use exa_native_client::{inspection::Change, Controller};
use fixture::Sandbox;
use std::{
    collections::BTreeMap,
    time::{Duration, Instant},
};

fn bag(g: &Controller) -> BTreeMap<String, u64> {
    let mut items = BTreeMap::new();
    for cell in g.frame().world.inventory.slots.iter().flatten() {
        *items.entry(cell.item_id.clone()).or_default() += u64::from(cell.quantity);
    }
    items
}

impl Run {
    fn join_flow(&mut self, first: bool) -> Result<()> {
        self.wait("Sandbox connection", |g| {
            let f = g.frame();
            f.flow == Flow::World
                && f.connected
                && f.local_running
                && f.frontier_source.is_some()
                && f.world.ready
                && f.world.body.grounded
                && f.world.survival.is_none()
                && f.world
                    .online()
                    .is_some_and(|o| o.allows_input() && o.tick().is_some())
        })?;
        if first {
            self.issue("tp -0.5 81 19", "已传送至")?;
        }
        self.wait("Sandbox meters", |g| {
            Readings::read(g).is_ok_and(|r| r.stopped())
        })?;
        let r = Readings::read(&self.c.game)?;
        if first {
            ensure!(
                r.left > 0.
                    && r.left < 3000.
                    && r.right > 4000.
                    && (r.left + r.right - 7000.).abs() < EPS
            );
        }
        eprintln!("Connected, tanks {:.6} / {:.6} L", r.left, r.right);
        Ok(())
    }

    fn supply_flow(&mut self) -> Result<()> {
        let mut expected = bag(&self.c.game);
        let rev = self.c.game.frame().world.inventory.revision;
        for (item, n) in [
            ("tank", 2),
            ("pipe", 16),
            ("pump", 2),
            ("valve", 4),
            ("vessel", 4),
            ("heat_exchanger", 1),
            ("pipe_rack", 8),
            ("column", 1),
            ("reflux_column", 1),
            ("condenser", 1),
            ("reboiler", 1),
            ("tee", 2),
        ] {
            *expected.entry(format!("exa:{item}")).or_default() += n;
        }
        self.issue("industry kit", "已领取工业测试补给")?;
        self.wait("Complete kit", |g| {
            g.frame().world.inventory.revision == rev + 1 && bag(g) == expected
        })?;
        let right = Readings::read(&self.c.game)?.right;
        for (amount, command, receipt) in [
            (0., "industry drain 1", "设备 1 已排空，外部排出已记账"),
            (
                3000.,
                "industry fill 1 3000 293.15",
                "已向设备 1 注入 3000 L 测试水（293.15 K）",
            ),
        ] {
            self.aim_flow_device(1)?;
            let before = self.c.game.frame().world.terrain.equipment[&1].revision;
            self.circuit.as_mut().context("Inactive monitor")?.pending = Some(right + amount);
            self.issue(command, receipt)?;
            self.wait("External exchange", |g| {
                g.frame().world.terrain.equipment[&1].revision > before
                    && Readings::read(g).is_ok_and(|r| {
                        r.stopped() && (r.left - amount).abs() < EPS && r.right == right
                    })
            })?;
            let monitor = self.circuit.as_mut().context("Inactive monitor")?;
            monitor.total = monitor.pending.take().context("Missing exchange")?;
            let inlet = &self.c.game.frame().world.terrain.equipment[&1];
            if amount == 0. {
                ensure!(inlet.contents.is_empty());
            } else {
                ensure!(inlet
                    .reading
                    .as_ref()
                    .and_then(|r| r.temperature_k)
                    .is_some_and(|t| (t - 293.15).abs() < EPS));
            }
            eprintln!(
                "Inlet {amount} L, total {:.6} L, revision {}",
                monitor.total, inlet.revision
            );
        }
        self.inspect_flow_device(1)?;
        let devices = &self.c.game.frame().world.terrain.equipment;
        let pressure = |id| {
            devices[&id]
                .reading
                .as_ref()
                .and_then(|r| r.pressure_pa)
                .context("Missing tank pressure")
        };
        ensure!(pressure(1)? < pressure(6)?);
        Ok(())
    }

    fn stable_flow(&mut self, enabled: bool, opening: f64) -> Result<()> {
        self.wait("Stationary water", |g| {
            Readings::read(g).is_ok_and(|r| r.stopped())
        })?;
        let first = Readings::read(&self.c.game)?;
        let until = seconds(&self.c.game)? + 2;
        let deadline = Instant::now() + Duration::from_secs(8);
        loop {
            self.frame()?;
            let r = Readings::read(&self.c.game)?;
            ensure!(
                r.stopped()
                    && r.enabled == enabled
                    && r.opening == opening
                    && r.left == first.left
                    && r.right == first.right,
                "Unexpected transfer or control change"
            );
            if seconds(&self.c.game)? >= until {
                eprintln!(
                    "Stationary at pump={enabled}, opening={opening}, {:.6} / {:.6} L",
                    r.left, r.right
                );
                return Ok(());
            }
            ensure!(Instant::now() < deadline, "Stalled world clock");
        }
    }

    fn positive_flow(&mut self, opening: f64) -> Result<()> {
        let before = Readings::read(&self.c.game)?;
        let deadline = Instant::now() + Duration::from_secs(12);
        loop {
            let layout = self.frame()?;
            let r = Readings::read(&self.c.game)?;
            if let Some(rate) = r.pumping(before, opening) {
                ensure!(
                    layout.has(&format!("+{rate:.3} L/s")),
                    "Missing live flow rate"
                );
                eprintln!(
                    "Positive flow at opening={opening}, {rate:.3} L/s, {:.6} / {:.6} L",
                    r.left, r.right
                );
                return Ok(());
            }
            ensure!(
                Instant::now() < deadline,
                "No measured transfer after pump or valve echo"
            );
        }
    }

    fn run_flow(&mut self, copy: &mut Sandbox) -> Result<()> {
        self.join_flow(true)?;
        self.circuit = Some(Monitor::new(7000.));
        self.supply_flow()?;
        self.stable_flow(false, 0.5)?;
        self.switch_flow(3, Change::Pump(true))?;
        self.positive_flow(0.5)?;
        self.switch_flow(4, Change::Valve(0.))?;
        self.stable_flow(true, 0.)?;
        ensure!(
            self.frame()?.has("当前 全关"),
            "Missing closed valve indication"
        );
        self.switch_flow(4, Change::Valve(0.25))?;
        self.positive_flow(0.25)?;
        self.switch_flow(3, Change::Pump(false))?;
        self.stable_flow(false, 0.25)?;

        let monitor = self.circuit.take().context("Inactive monitor")?;
        let f = self.c.game.frame();
        let (generation, source) = (f.generation, f.frontier_source);
        let mut inventory = f.world.inventory.clone();
        inventory.revision = 0;
        let facts = |g: &Controller| {
            let mut map = g.frame().world.terrain.equipment.clone();
            for d in map.values_mut() {
                d.reading = None;
            }
            map
        };
        let devices = facts(&self.c.game);
        let effects = self.c.game.disconnect();
        self.c.apply(effects, &Forbidden);
        self.wait("First sandbox shutdown", |g| {
            let f = g.frame();
            f.flow == Flow::Home && !f.connected && !f.local_running && !f.shutdown_pending
        })?;
        ensure!(self.c.game.frame().world.terrain.equipment.is_empty());
        copy.stopped()?;
        let effects = self.c.game.start(&self.start, Mode::Sandbox)?;
        self.c.apply(effects, &Forbidden);
        self.join_flow(false)?;
        let f = self.c.game.frame();
        ensure!(f.generation > generation && f.frontier_source != source);
        ensure!(
            f.world.inventory == inventory && facts(&self.c.game) == devices,
            "Reopened state differs"
        );
        self.circuit = Some(monitor);
        self.stable_flow(false, 0.25)?;
        self.switch_flow(3, Change::Pump(true))?;
        self.positive_flow(0.25)?;
        self.switch_flow(3, Change::Pump(false))?;
        self.stable_flow(false, 0.25)
    }
}

#[test]
#[ignore = "Requires an isolated local sandbox and fresh EXA_SANDBOX_SOURCE and EXA_SANDBOX_RUN"]
fn sandbox_flow_with_test_power() -> Result<()> {
    let mut copy = Sandbox::claim()?;
    let mut run = match Run::open_local(&copy.root, &copy.save, false) {
        Ok(run) => run,
        Err(e) => {
            copy.unchanged()?;
            return Err(e);
        }
    };
    let mut first = run.run_flow(&mut copy).err();
    let samples = run.circuit.take().map_or(0, |m| m.samples);
    for (stage, check) in [
        ("Exit", run.quit()),
        ("Original files", copy.unchanged()),
        ("Stopped checkpoint", copy.stopped()),
    ] {
        if let Err(e) = check {
            eprintln!("{stage} failed: {e}");
            first.get_or_insert(e);
        } else {
            eprintln!("{stage} verified");
        }
    }
    if let Some(e) = first {
        return Err(e);
    }
    eprintln!("Sandbox water circuit verified across {samples} monitored frames");
    Ok(())
}
