//! Record only published facts. Freeze production totals on shutdown so claims cannot increase output.
use super::super::plan::*;
use anyhow::{ensure, Context, Result};
use exa_client_runtime::{utility::UtilityInventory, Controller, Flow};
use serde_json::{json, Value};
use std::{fs::File, io::Write, time::Instant};

pub(crate) const NEEDS: [&str; 3] = [
    "已使用 饮用水",
    "已从水面饮水",
    "已领取口粮和饮用水各一份、绷带两件",
];

pub(crate) fn seconds(g: &Controller) -> Result<u64> {
    Ok(g.frame()
        .world
        .calendar
        .context("Missing world clock")?
        .1
        .elapsed_seconds())
}

pub(super) const ORDER: [&str; 25] = [
    "initial",
    "load-slot-9",
    "load-slot-14",
    "no-load",
    "without-power-6",
    "without-power-8",
    "unpowered",
    "powered",
    "control-3-false",
    "control-2-true",
    "closed-valve",
    "control-3-true",
    "pumping",
    "wire-cut",
    "outage",
    "restored",
    "generator-off",
    "collected",
    "U",
    "pond",
    "H",
    "K",
    "before-restart",
    "reopened",
    "final",
];

#[derive(Clone, Copy, Debug, PartialEq)]
pub(crate) struct Balance {
    pub left: f64,
    pub right: f64,
    pub stock: u32,
    pub fuel: u64,
}

impl Balance {
    pub fn read(g: &Controller) -> Result<Self> {
        let map = &g.frame().world.terrain.equipment;
        let liters = |id| -> Result<f64> {
            match map
                .get(&id)
                .context("Missing atmospheric tank")?
                .contents
                .as_slice()
            {
                [] => Ok(0.),
                [a] if a.material == "icheme:water" && a.moles > 0. => Ok(a.moles * 0.01801528),
                _ => anyhow::bail!("Unexpected tank contents"),
            }
        };
        let Some(UtilityInventory::Fuel(fuel)) = map.get(&15).context("Missing generator")?.utility
        else {
            anyhow::bail!("Missing fuel reading")
        };
        let Some(UtilityInventory::DrinkingWater(stock)) =
            map.get(&8).context("Missing purifier")?.utility
        else {
            anyhow::bail!("Missing product reading")
        };
        Ok(Self {
            left: liters(1)?,
            right: liters(5)?,
            stock,
            fuel,
        })
    }

    fn check(self, i: usize, produced: u32, closed: u64) -> Result<u64> {
        ensure!(produced <= 64 && produced == self.stock + if i >= 17 { 11 } else { 0 });
        let total = self.left + self.right + 0.5 * f64::from(produced);
        let n = (total / 10.).round() as u64;
        ensure!(
            self.left >= 0.
                && self.right >= 0.
                && total < 7100.
                && (total - 10. * n as f64).abs() < 1e-8
        );
        ensure!(i > 6 || n == 0);
        ensure!(i > 10 || self.right == 0. && produced == 0);
        let loaded: u64 = match i {
            0 => 0,
            1 => 240_000_000,
            _ => 1_200_000_000,
        };
        let paid = loaded
            .checked_sub(self.fuel + n * 200_000 + u64::from(produced) * 300_000)
            .context("Insufficient fuel for intake and purification")?;
        let work = (self.right + 0.5 * f64::from(produced)) * 50_000.;
        if work == 0. {
            ensure!(paid == 0);
        } else {
            let margin = paid as f64 - work;
            ensure!(i > 10 && n > closed && margin >= -1e-5 && margin < (n - closed) as f64 + 1e-5);
        }
        Ok(n)
    }
}

fn sequence(i: usize, label: &str, prev: [u64; 4], next: [u64; 4]) -> Result<()> {
    ensure!(ORDER.get(i) == Some(&label));
    if i != 0 {
        ensure!(next[0] > prev[0] && next[1] >= prev[1]);
        ensure!((next[2] != prev[2]) == (i == 23) && (next[3] != prev[3]) == (i == 23));
        ensure!(i != 14 || next[1] >= prev[1] + 2);
    }
    Ok(())
}

pub(crate) struct Book {
    file: File,
    identity: String,
    start: Instant,
    index: usize,
    prev: [u64; 4],
    closed: u64,
    produced: Option<u32>,
    hammer: Option<[u8; 16]>,
    last: Option<Value>,
}

impl Book {
    pub(super) fn completed(&self) -> bool {
        self.index == ORDER.len()
    }

    pub fn new(file: File, identity: String) -> Self {
        Self {
            file,
            identity,
            start: Instant::now(),
            index: 0,
            prev: [0; 4],
            closed: 0,
            produced: None,
            hammer: None,
            last: None,
        }
    }

    fn slots(&mut self, g: &Controller) -> Result<Vec<Value>> {
        let i = self.index;
        let w = g.frame().world;
        let bag = &w.inventory;
        let rev = match i {
            0 | 23 | 24 => 0,
            1 => 1,
            2..=12 => 2,
            13 | 14 => 3,
            15 | 16 => 4,
            17 => 5,
            18..=20 => 6,
            _ => 7,
        };
        let selected = match i {
            15 => 6,
            18..=21 => 0,
            22..=24 => 1,
            _ => 2,
        };
        ensure!(bag.revision == rev && bag.selected == selected && bag.slots.len() == 36);
        let mut rows = Vec::new();
        for (slot, cell) in bag.slots.iter().enumerate() {
            let expected = match slot {
                0 if i >= 17 => Some((
                    "exa:drinking_water",
                    if (18..=20).contains(&i) { 10 } else { 11 },
                )),
                1 => Some((HAMMER, 1)),
                2 if i >= 21 => Some(("exa:ration", 1)),
                3 if i >= 21 => Some(("exa:bandage", 2)),
                4 => Some((PIPE, 7)),
                6 => Some((CABLE, if matches!(i, 13 | 14) { 18 } else { 17 })),
                9 if i == 0 => Some((WOOD, 1)),
                14 if i < 2 => Some((COAL, 1)),
                _ => None,
            };
            ensure!(
                cell.as_ref().map(|a| (a.item_id.as_str(), a.quantity)) == expected,
                "Inventory slot {slot} mismatch"
            );
            let mut row = json!({});
            if let Some(a) = cell {
                row = json!({"item_id":a.item_id,"quantity":a.quantity});
                ensure!(a.instance.is_some() == (slot == 1));
                if let Some(tool) = a.instance {
                    let max = w
                        .item_registry
                        .as_ref()
                        .and_then(|r| r.get(HAMMER))
                        .and_then(|d| d.durability_max);
                    ensure!(
                        tool.uuid != [0; 16]
                            && *self.hammer.get_or_insert(tool.uuid) == tool.uuid
                            && tool.durability == 13
                            && max == Some(40)
                    );
                    row["instance_id"] = json!(format!("{:032x}", u128::from_be_bytes(tool.uuid)));
                    row["durability"] = json!(tool.durability);
                    row["durability_max"] = json!(max);
                }
            }
            rows.push(row);
        }
        Ok(rows)
    }

    pub fn mark(&mut self, g: &Controller, label: &str) -> Result<()> {
        let f = g.frame();
        let w = f.world;
        let s = w.survival.as_ref().context("Missing survival snapshot")?;
        let n = &s.needs;
        let o = w.online().context("Missing online source")?;
        ensure!(f.connected && f.local_running && f.flow == Flow::World && o.allows_input());
        ensure!(
            Some(o.source().connection) == f.frontier_source
                && o.source().player_id == w.player_id
                && w.player_id == 1
        );
        ensure!(o
            .private()
            .is_some_and(|p| p.player_id == w.player_id && p.generation == s.life.generation));
        ensure!(
            w.hp == 100
                && !w.flying
                && w.body.grounded
                && s.life.generation == 1
                && w.items.is_empty()
        );
        let i = self.index;
        let now = [
            self.start.elapsed().as_millis().try_into()?,
            seconds(g)?,
            f.generation,
            o.source().connection,
        ];
        sequence(i, label, self.prev, now)?;
        let b = Balance::read(g)?;
        if i == 16 {
            ensure!(b.stock > 11 && b.fuel > 0 && b.left > 0. && b.right > 0.);
            self.produced = Some(b.stock);
        }
        let produced = self.produced.unwrap_or(b.stock);
        let steps = b.check(i, produced, self.closed)?;
        if i == 10 {
            self.closed = steps;
        }
        let slots = self.slots(g)?;
        let v = g.craft_state();
        let owner = v.owner.context("Missing crafting data")?;
        let profession = owner.progression.profession();
        ensure!(profession.is_none() && owner.active.is_none() && v.pending_id.is_none());
        ensure!(
            v.skills.iter().map(|s| (s.skill_name, s.xp)).eq([
                ("木工", 6),
                ("急救", 0),
                ("机械", 24)
            ]),
            "Unexpected skill levels"
        );
        let skills: Vec<_> = v.skills.iter().map(|s| {
            json!({"skill": s.skill_name, "xp": s.xp, "selected": profession == Some(s.profession)})
        }).collect();
        let request = match i {
            18 | 19 => 1,
            20 => 2,
            21 | 22 => 3,
            _ => 0,
        };
        ensure!(n.request_id == request && (n.claim_in > 0) == (21..=24).contains(&i));
        ensure!(if request == 0 {
            n.feedback.is_empty()
        } else {
            n.feedback.starts_with(NEEDS[request as usize - 1])
        });
        let mut devices = json!({});
        for d in w.terrain.equipment.values() {
            ensure!(d.valid());
            let utility = match d.utility {
                Some(UtilityInventory::Fuel(m)) => json!({"fuel_mj":m}),
                Some(UtilityInventory::DrinkingWater(k)) => json!({"drinking_water":k}),
                None => json!({}),
            };
            let contents: Vec<_> = d
                .contents
                .iter()
                .map(|a| json!({"material":a.material,"moles":a.moles}))
                .collect();
            let reading = d
                .reading
                .as_ref()
                .map(|r| json!({"status":r.status,"flow_m3_s":r.flow_m3_s}));
            devices[d.id.to_string()] = json!({
                "id": d.id, "revision": d.revision, "kind": d.kind as u8,
                "axis": d.axis, "origin": d.origin,
                "diameter": d.size()[0], "height": d.size()[1],
                "enabled": d.enabled, "unit_enabled": d.unit_enabled,
                "opening": d.opening, "pump_reversed": d.pump_reversed,
                "empty": d.is_empty(), "internal_energy_j": d.internal_energy_j,
                "contents": contents, "utility": utility, "reading": reading
            });
        }
        let [x, y, z] = w.authoritative_body().position;
        let row = json!({
            "label": label, "ms": now[0], "elapsed_seconds": now[1],
            "generation": f.generation, "uuid": self.identity,
            "player_id": w.player_id, "life_generation": s.life.generation, "hp": w.hp,
            "body_position": format!("({x}, {y}, {z})"), "skills": skills,
            "profession": v.skills.iter().find(|t| Some(t.profession) == profession)
                .map_or("", |t| t.profession_name),
            "food": n.food, "water": n.water, "claim_in": n.claim_in,
            "needs_request": n.request_id, "needs_feedback": n.feedback,
            "inventory_revision": w.inventory.revision, "selected_slot": w.inventory.selected,
            "inventory_slots": slots, "equipment_geometry_revision": w.equipment_geometry_revision,
            "devices": devices, "left_l": b.left, "right_l": b.right,
            "fuel_mj": b.fuel, "stock": b.stock, "produced": produced
        });
        if let Some(last) = &self.last {
            ensure!(n.food as u64 <= last["food"].as_u64().unwrap());
            ensure!((n.water as u64 > last["water"].as_u64().unwrap()) == matches!(i, 18 | 20));
            if i >= 3 {
                ensure!(
                    b.fuel <= last["fuel_mj"].as_u64().unwrap()
                        && u64::from(produced) >= last["produced"].as_u64().unwrap()
                );
            }
        }
        writeln!(self.file, "{row}")?;
        self.file.flush()?;
        eprintln!("{label} t={} {b:?} total {produced}", now[1]);
        self.last = Some(row);
        self.index += 1;
        self.prev = now;
        Ok(())
    }
}

#[test]
fn stage_clock_and_source_must_agree() -> Result<()> {
    let before = [1, 9, 1, 7];
    sequence(23, "reopened", before, [2, 9, 2, 8])?;
    for bad in [[1, 9, 2, 8], [2, 8, 2, 8], [2, 9, 1, 8], [2, 9, 2, 7]] {
        ensure!(sequence(23, "reopened", before, bad).is_err());
    }
    ensure!(sequence(14, "outage", before, [2, 10, 1, 7]).is_err());
    ensure!(sequence(14, "restored", before, [2, 11, 1, 7]).is_err());
    sequence(14, "outage", before, [2, 11, 1, 7])
}

#[test]
fn measured_dispatch_and_batch() -> Result<()> {
    let b = Balance {
        left: 1470.,
        right: 24.,
        stock: 1,
        fuel: 1_200_000_000 - 150 * 200_000 - 12 * 300_000 - 30 * 50_000,
    };
    ensure!(b.check(17, 12, 135)? == 150);
    ensure!(b.check(16, 12, 135).is_err());
    ensure!(b.check(17, 12, 150).is_err());
    ensure!(Balance {
        fuel: b.fuel - 16,
        ..b
    }
    .check(17, 12, 135)
    .is_err());
    ensure!(Balance { left: 1471., ..b }.check(17, 12, 135).is_err());
    Ok(())
}
