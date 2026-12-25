//! Reconcile asynchronous receipts and device snapshots independently. Count only the first completion.
use anyhow::{ensure, Context, Result};
use exa_native_client::{
    utility::{UtilityInventory, UtilityStatus},
    Controller, Flow,
};
use serde_json::{json, Value};

pub(super) const IDS: [u64; 8] = [1, 3, 1, 3, 3, 1, 1, 4];

#[derive(Clone, Copy, Debug, PartialEq, Eq, Default)]
pub(super) struct Status {
    pub n: usize,
    pub pending: bool,
}

impl Status {
    pub fn read(g: &Controller) -> Result<Self> {
        let (id, n, pending) = match g.utility_status() {
            UtilityStatus::Idle => return Ok(Self::default()),
            UtilityStatus::Pending { id, request_id } => (*id, *request_id, true),
            UtilityStatus::Finished(r) if r.success && !r.message.is_empty() => {
                (r.id, r.request_id, false)
            }
            _ => anyhow::bail!("Local request failed or outcome unknown"),
        };
        let n = usize::try_from(n)?;
        ensure!(n > 0 && IDS.get(n - 1) == Some(&id));
        Ok(Self { n, pending })
    }

    pub fn record(self) -> Value {
        if self.n == 0 {
            return Value::Null;
        }
        json!({"id":IDS[self.n-1],"request_id":self.n,"success":(!self.pending).then_some(true)})
    }
}

#[derive(Default)]
pub(super) struct Book {
    pub requests: usize,
    pub receipts: usize,
    pub ready_at: u64,
}

impl Book {
    pub fn observe(&mut self, status: Status, tick: u64, reopened: bool) -> Result<()> {
        if reopened {
            ensure!(self.requests == 8 && self.receipts == 8 && status == Status::default());
            return Ok(());
        }
        ensure!(status.n == self.requests);
        if status.pending {
            ensure!(self.requests == self.receipts + 1);
        } else if self.requests != self.receipts {
            ensure!(self.requests == self.receipts + 1);
            self.receipts += 1;
            self.ready_at = tick.checked_add(7).context("Timestamp overflow")?;
        }
        Ok(())
    }

    pub fn dispatch(&mut self, n: usize, before: Status, after: Status, tick: u64) -> Result<()> {
        if n == 0 {
            ensure!(before == after);
            return Ok(());
        }
        ensure!(
            n <= 8
                && n == self.requests + 1
                && self.requests == self.receipts
                && tick >= self.ready_at
        );
        ensure!(before.n == self.requests && !before.pending && after.n == n && after.pending);
        self.requests = n;
        Ok(())
    }
}

#[derive(Clone, Debug, Default, PartialEq)]
pub(super) struct Ledger {
    pub coal: u32,
    pub water: u32,
    pub fuel: u64,
    pub reserve: u32,
    pub generator: bool,
    pub purifier: bool,
    pub moles: f64,
    pub energy: f64,
}

impl Ledger {
    pub fn matches(&self, n: usize) -> bool {
        let produced = self.reserve + self.water;
        if self.coal != if n == 0 { 2 } else { 1 }
            || self.water != if n >= 4 { 3 } else { 0 }
            || self.generator != (3..6).contains(&n)
            || self.purifier != (2..5).contains(&n)
            || produced > 6
            || (n < 3 && produced != 0)
            || (n >= 4 && produced != 6)
        {
            return false;
        }
        let fuel = if (1..7).contains(&n) {
            960_000_000 - 300_000 * u64::from(produced)
        } else {
            0
        };
        let liters = if n == 8 {
            0.
        } else {
            3.25 - 0.5 * f64::from(produced)
        };
        self.fuel == fuel
            && (self.moles * 0.01801528 - liters).abs() < 1e-10
            && (self.energy - liters * 83600.).abs() < 1e-6
            && (n != 8 || self.moles == 0. && self.energy == 0.)
    }
}

#[derive(Clone, Debug, Default)]
pub(super) struct Sample {
    pub generation: u64,
    pub source: u64,
    pub player: u32,
    pub life: u32,
    pub tick: u64,
    pub ack: u32,
    pub inventory: u64,
    pub status: Status,
    pub target: Option<u64>,
    pub inspection: Option<u64>,
    pub ledger: Ledger,
    pub shortage: bool,
    pub revisions: [u64; 4],
    pub slots: Value,
    pub record: Value,
}

impl Sample {
    pub fn read(g: &Controller) -> Result<Self> {
        let f = g.frame();
        let w = f.world;
        ensure!(f.flow == Flow::World && f.local_running && f.connected && !f.demo);
        ensure!(!f.seat_pending && !f.shutdown_pending && !f.local_error);
        ensure!(w.ready && !w.dead() && w.hp > 0 && w.craft_view().is_some());
        let online = w.online().context("Missing online state")?;
        let source = online.source();
        let life = w.survival.as_ref().context("Missing survival state")?.life;
        let private = online.private().context("Missing local player snapshot")?;
        ensure!(Some(source.connection) == f.frontier_source && online.allows_input());
        ensure!(source.player_id == w.player_id && private.player_id == w.player_id);
        ensure!(
            life.generation > 0 && life.died_at.is_none() && private.generation == life.generation
        );
        let mut s = Self {
            generation: f.generation,
            source: source.connection,
            player: w.player_id,
            life: life.generation,
            tick: online.tick().context("Missing authoritative timestamp")?,
            ack: w.last_ack(),
            inventory: w.inventory.revision,
            status: Status::read(g)?,
            target: g.industry().and_then(|v| v.target.map(|t| t.id)),
            inspection: g.inspection().map(|p| p.device.id),
            ..Self::default()
        };
        let position = w.authoritative_body().position;
        for [x, y, z] in [position, w.body.position] {
            ensure!(x == 31.5 && z == 33.5 && (y - 110.).abs() < 0.01);
        }
        ensure!(w.inventory.selected == 8);
        let mut slots = Vec::new();
        for (i, item) in w.inventory.slots.iter().enumerate() {
            let Some(item) = item else { continue };
            let q = item.quantity;
            ensure!(item.instance.is_none() && q > 0);
            match (i, item.item_id.as_str(), q) {
                (0, "exa:wood", 2) | (8, "exa:utility/cable", 1) => {}
                (11, "exa:coal_ore", 1..=2) => s.ledger.coal = q,
                (_, "exa:drinking_water", 1..=3) => s.ledger.water += q,
                _ => anyhow::bail!("Unexpected inventory change"),
            }
            slots.push(json!([i, item.item_id, q]));
        }
        ensure!(
            slots.iter().any(|v| v[0] == 0) && slots.iter().any(|v| v[0] == 8) && s.ledger.coal > 0
        );
        s.slots = json!(slots);
        let mut devices = Vec::new();
        ensure!(w.terrain.equipment.len() == 4);
        for (i, kind) in [
            "exa:utility/generator",
            "exa:utility/cable",
            "exa:utility/purifier",
            "exa:tank",
        ]
        .into_iter()
        .enumerate()
        {
            let id = i as u64 + 1;
            let d = w.terrain.equipment.get(&id).context("Missing device")?;
            ensure!(d.id == id && d.kind.item_id() == kind && d.origin == [29 + i as i32, 110, 30]);
            ensure!(
                d.valid()
                    && d.axis == 0
                    && d.pipe_ends.is_none()
                    && d.tank_size.is_none()
                    && d.column_design.is_none()
                    && !d.unit_enabled
                    && d.opening == 1.
                    && !d.pump_reversed
                    && d.thermal.is_none()
            );
            ensure!(id == 4 || d.contents.is_empty() && d.internal_energy_j == 0.);
            let stock = match (id, d.utility) {
                (1, Some(UtilityInventory::Fuel(n))) => {
                    s.ledger.fuel = n;
                    s.ledger.generator = d.enabled;
                    json!(n)
                }
                (3, Some(UtilityInventory::DrinkingWater(n))) => {
                    ensure!(n <= 6);
                    s.ledger.reserve = n;
                    s.ledger.purifier = d.enabled;
                    s.shortage = d
                        .reading
                        .as_ref()
                        .is_some_and(|r| r.status.contains("供电不足"));
                    json!(n)
                }
                (2 | 4, None) if !d.enabled => Value::Null,
                _ => anyhow::bail!("Device inventory type mismatch"),
            };
            if id == 4 {
                if let [m] = d.contents.as_slice() {
                    ensure!(m.material == "icheme:water" && m.moles > 0.);
                    s.ledger.moles = m.moles;
                } else {
                    ensure!(d.contents.is_empty());
                }
                s.ledger.energy = d.internal_energy_j;
            }
            s.revisions[i] = d.revision;
            devices.push(json!({"id":id,"kind":kind,"origin":d.origin,"revision":d.revision,
                "enabled":d.enabled,"stock":stock,"contents":d.contents,"internal_energy_j":d.internal_energy_j,"reading":d.reading}));
        }
        s.record = json!({"generation":s.generation,"source":s.source,"player":s.player,"life":s.life,
            "tick":s.tick,"ack":s.ack,"position":position,"slot":w.inventory.selected,"slots":s.slots,
            "inventory":s.inventory,"coal":s.ledger.coal,"water":s.ledger.water,"devices":devices,"status":s.status.record()});
        Ok(s)
    }

    pub fn follows(&self, p: &Self, reopen: bool) -> Result<()> {
        ensure!(self.life == p.life && self.tick >= p.tick);
        if reopen {
            ensure!(self.generation > p.generation && self.source != p.source && self.ack > 0);
            ensure!(
                self.ledger == p.ledger && self.slots == p.slots && self.revisions == p.revisions
            );
        } else {
            ensure!(
                self.source == p.source
                    && self.generation == p.generation
                    && self.player == p.player
            );
            ensure!(self.ack >= p.ack && self.inventory >= p.inventory);
            ensure!(self.revisions.iter().zip(p.revisions).all(|(a, b)| *a >= b));
            ensure!(self.ledger.water + self.ledger.reserve >= p.ledger.water + p.ledger.reserve);
        }
        Ok(())
    }
}
