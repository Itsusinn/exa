//! Read authoritative snapshots, inventory and inspection receipts from one frame. Never substitute preview IDs.
use anyhow::{ensure, Context, Result};
use exa_client_runtime::{
    design::Phase,
    inspection::{Change, Feedback, Instruments},
    Controller, Flow,
};
use serde_json::{json, Value};

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(super) struct Device {
    pub id: u64,
    pub revision: u64,
    pub origin: [i32; 3],
    pub size: Option<[u8; 2]>,
    pub running: bool,
}

impl Device {
    pub fn record(self) -> Value {
        json!({"id":self.id,"revision":self.revision,"origin":self.origin,
            "diameter":self.size.map(|s|s[0]),"height":self.size.map(|s|s[1]),
            "running":self.running})
    }

    pub fn started(self, old: Self) -> bool {
        !old.running
            && self.running
            && self.revision > old.revision
            && self.id == old.id
            && self.origin == old.origin
    }
}

#[derive(Default, Clone, Debug)]
pub(super) struct Sample {
    pub generation: u64,
    pub source: u64,
    pub player: u32,
    pub tick: u64,
    pub ack: u32,
    pub eye: [f32; 3],
    pub position: [f32; 3],
    pub slot: u8,
    pub inventory: u64,
    pub kit: Option<u64>,
    pub slots: [Option<u8>; 3],
    pub counts: [u32; 3],
    pub tank: Option<Device>,
    pub pump: Option<Device>,
    pub readings: Value,
    pub selected: Option<&'static str>,
    pub target: Option<u64>,
    pub preview: Option<([i32; 3], bool)>,
    pub size: Option<[u8; 2]>,
    pub inspecting: Option<u64>,
    pub confirmed: bool,
    pub design: Value,
    pub revision: String,
    pub column: Value,
    pub report: Value,
    pub solved: bool,
}

pub(super) const ITEMS: [&str; 3] = ["exa:tank", "exa:pump", "exa:column"];

impl Sample {
    pub fn read(game: &Controller) -> Result<Self> {
        let f = game.frame();
        let w = f.world;
        ensure!(f.flow == Flow::World && f.local_running && f.connected && !f.demo);
        ensure!(!f.seat_pending && !f.shutdown_pending && !f.local_error);
        ensure!(w.ready && !w.dead() && w.hp > 0 && w.survival.is_none());
        let online = w.online().context("Missing online authoritative state")?;
        let source = online.source();
        ensure!(Some(source.connection) == f.frontier_source && online.allows_input());
        ensure!(source.player_id == w.player_id);
        let mut s = Self {
            generation: f.generation,
            source: source.connection,
            player: w.player_id,
            tick: online.tick().context("Missing authoritative timestamp")?,
            ack: w.last_ack(),
            eye: game.camera().context("Missing eye position")?.eye,
            position: w.authoritative_body().position,
            slot: w.inventory.selected,
            inventory: w.inventory.revision,
            ..Self::default()
        };
        for line in &w.log {
            if line.text.starts_with("已领取工业测试补给，") {
                ensure!(s.kit.replace(line.turn).is_none() && line.turn <= s.tick);
            }
        }
        for (slot, entry) in w.inventory.slots.iter().enumerate() {
            let Some(entry) = entry else { continue };
            if let Some(i) = ITEMS.iter().position(|&id| id == entry.item_id) {
                ensure!(slot < 9 && s.slots[i].replace(slot as u8).is_none());
                s.counts[i] = entry.quantity;
            }
        }
        for d in w.terrain.equipment.values() {
            let device = Device {
                id: d.id,
                revision: d.revision,
                origin: d.origin,
                size: d.tank_size.map(|t| [t.diameter, t.height]),
                running: d.enabled,
            };
            ensure!(d.id != 0);
            match d.kind.item_id() {
                "exa:tank" => {
                    ensure!(s.tank.replace(device).is_none() && device.size == Some([3, 4]));
                    let m = Instruments::read(d);
                    s.readings = json!({"liquid_m3":m.liquid_m3,"pressure_pa":m.pressure_pa,
                        "capacity_m3":m.design_capacity_m3});
                }
                "exa:pump" => ensure!(s.pump.replace(device).is_none()),
                _ => anyhow::bail!("Unexpected device"),
            }
        }
        if let Some(b) = game.industry() {
            s.selected = b.selected.map(|k| k.item_id());
            s.target = b.target.map(|d| d.id);
            s.column = json!(b.column);
            s.size = b.tank.map(|t| [t.diameter, t.height]);
            if let Some(p) = b.preview {
                ensure!(Some(p.device.kind.item_id()) == s.selected);
                ensure!(p.device.tank_size.map(|t| [t.diameter, t.height]) == s.size);
                s.preview = Some((p.device.origin, p.blocked.is_some()));
            }
        }
        if let Some(p) = game.inspection() {
            s.inspecting = Some(p.device.id);
            s.confirmed = p.feedback == &Feedback::Confirmed(Change::Pump(true));
        }
        if let Some(view) = game.design() {
            s.design = json!(view.draft());
            s.revision = format!("{:?}", view.revision());
            let r = view.report;
            s.report = json!({"phase":format!("{:?}",r.phase),"request":r.request_id,
                "outdated":r.outdated,"stages":r.result.map(|v|v.stages.len()),
                "condenser_w":r.result.map(|v|v.condenser_duty_w),
                "reboiler_w":r.result.map(|v|v.reboiler_duty_w)});
            s.solved = r.phase == Phase::Completed
                && !r.outdated
                && r.request_id.is_some()
                && r.result.is_some_and(|v| {
                    v.valid()
                        && view.submitted == Some(&v.spec)
                        && json!(v.spec) == s.design["spec"]
                        && v.stages.len() == 7
                        && v.condenser_duty_w > 0.
                        && v.reboiler_duty_w > 0.
                        && v.max_energy_residual_w < 0.1
                        && v.max_component_residual_mol_s < 1e-6
                });
        }
        Ok(s)
    }

    pub fn follows(&self, old: &Self) -> Result<()> {
        ensure!(self.generation == old.generation && self.source == old.source);
        ensure!(self.player == old.player && self.tick >= old.tick && self.ack >= old.ack);
        ensure!(self.inventory >= old.inventory);
        ensure!(old.kit.is_none() || old.kit == self.kit);
        Ok(())
    }

    pub fn reopened(&self, old: &Self) -> Result<()> {
        ensure!(self.generation > old.generation && self.source != old.source);
        ensure!(self.tick >= old.tick && self.kit.is_none() && self.ack > 0);
        ensure!(self.counts == [1, 1, 1] && self.counts == old.counts);
        ensure!(self.tank.is_some() && self.tank == old.tank);
        ensure!(self.pump.is_some_and(|p| p.running) && self.pump == old.pump);
        Ok(())
    }

    pub fn record(&self) -> Value {
        json!({"generation":self.generation,"source":self.source,"player":self.player,
            "tick":self.tick,"ack":self.ack,"position":self.position,"slot":self.slot,
            "inventory":self.inventory,"kit":self.kit,"slots":self.slots,
            "tank_count":self.counts[0],"pump_count":self.counts[1],"column_count":self.counts[2],
            "tank":self.tank.map(Device::record),"pump":self.pump.map(Device::record),
            "readings":self.readings})
    }

    pub fn industry(&self) -> Value {
        json!({"selected":self.selected,"target":self.target,"size":self.size,
            "preview":self.preview.map(|(origin,blocked)|json!({"origin":origin,"blocked":blocked})),
            "inspection":self.inspecting,"confirmed":self.confirmed,"design":self.design,
            "revision":self.revision,"report":self.report,"solved":self.solved,"column":self.column})
    }
}
