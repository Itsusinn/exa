//! Reconstruct balances from inventory slots and four devices. Exclude derived readings on reopen.
use super::{ledger::Balance, *};

fn inventory(a: &Value) -> Result<(u64, u64)> {
    let slots = a["slots"].as_array().context("missing inventory")?;
    ensure!(a["slot"] == 8 && (3..=6).contains(&slots.len()));
    let mut last = None;
    let mut fixed = Vec::new();
    let mut water = 0;
    for entry in slots {
        let (slot, item, count): (u8, String, u32) = serde_json::from_value(entry.clone())?;
        ensure!(slot < 36 && last.is_none_or(|n| slot > n) && count > 0);
        last = Some(slot);
        if item == "exa:drinking_water" {
            ensure!(count <= 3);
            water += u64::from(count);
        } else {
            fixed.push(entry);
        }
    }
    let coal = number(a, "coal")?;
    ensure!((1..=2).contains(&coal) && number(a, "water")? == water && water <= 3);
    ensure!(
        json!(fixed)
            == json!([
                [0, "exa:wood", 2],
                [8, "exa:utility/cable", 1],
                [11, "exa:coal_ore", coal]
            ])
    );
    Ok((coal, water))
}

fn device(d: &Value, index: usize) -> Result<Value> {
    let kind = [
        "exa:utility/generator",
        "exa:utility/cable",
        "exa:utility/purifier",
        "exa:tank",
    ][index];
    ensure!(d.as_object().is_some_and(|o| o.len() == 9));
    ensure!(
        d["id"] == index + 1 && d["kind"] == kind && d["origin"] == json!([29 + index, 110, 30])
    );
    ensure!(number(d, "revision")? > index as u64);
    if matches!(index, 1 | 3) {
        ensure!(d["enabled"] == false && d.get("stock") == Some(&Value::Null));
    }
    if index != 3 {
        ensure!(d["contents"] == json!([]) && d["internal_energy_j"].as_f64() == Some(0.));
    }
    let mut facts = d.clone();
    let reading = facts
        .as_object_mut()
        .unwrap()
        .remove("reading")
        .context("missing reading")?;
    if !reading.is_null() {
        ensure!(reading.as_object().is_some_and(|m| m.len() == 7));
        ensure!(reading["status"].as_str().is_some_and(|s| s.len() <= 1024));
        ensure!(reading.get("thermal") == Some(&Value::Null));
        for key in ["temperature_k", "pressure_pa"] {
            ensure!(reading
                .get(key)
                .is_some_and(|v| v.is_null() || v.as_f64().is_some_and(|x| x >= 0.)));
        }
        for key in ["volume_m3", "capacity_m3", "flow_m3_s"] {
            let x = reading[key].as_f64().context("reading format")?;
            ensure!(if index == 3 {
                key == "flow_m3_s" || x >= 0.
            } else {
                x == 0.
            });
        }
    }
    Ok(facts)
}

pub(super) struct Sample {
    pub tick: u64,
    pub ack: u64,
    pub inventory: u64,
    pub generation: u64,
    pub source: u64,
    pub player: u64,
    pub facts: Value,
    pub balance: Balance,
}

impl Sample {
    pub fn read(a: &Value) -> Result<Self> {
        ensure!(a.as_object().is_some_and(|m| m.len() == 14) && a.get("status").is_some());
        let [x, y, z] = serde_json::from_value::<[f64; 3]>(a["position"].clone())?;
        ensure!(x == 31.5 && z == 33.5 && (y - 110.).abs() < 0.01);
        let (coal, water) = inventory(a)?;
        let devices = a["devices"].as_array().context("device list")?;
        ensure!(devices.len() == 4);
        let persistent = devices
            .iter()
            .enumerate()
            .map(|(i, d)| device(d, i))
            .collect::<Result<Vec<_>>>()?;
        let tank = &devices[3];
        let energy = tank["internal_energy_j"]
            .as_f64()
            .context("raw water internal energy")?;
        let moles = match tank["contents"].as_array().context("raw water")?.as_slice() {
            [] if energy == 0. => 0.,
            [m] if m["material"] == "icheme:water"
                && m.as_object().is_some_and(|v| v.len() == 2) =>
            {
                m["moles"]
                    .as_f64()
                    .filter(|x| *x > 0.)
                    .context("invalid amount of substance")?
            }
            _ => anyhow::bail!("water composition and internal energy disagree"),
        };
        let life = number(a, "life")?;
        let reading = &tank["reading"];
        if !reading.is_null() {
            let volume = moles * 0.01801528 / 1000.;
            let capacity = std::f64::consts::PI * 0.9 * 0.9 * 2.8;
            for (key, expected) in [
                ("volume_m3", volume),
                ("capacity_m3", capacity),
                ("pressure_pa", 101325.),
            ] {
                ensure!(
                    reading[key]
                        .as_f64()
                        .is_some_and(|x| (x - expected).abs() < 1e-9),
                    "atmospheric tank reading mismatch"
                );
            }
            if moles == 0. {
                ensure!(reading["temperature_k"].is_null());
            } else {
                ensure!(reading["temperature_k"]
                    .as_f64()
                    .is_some_and(|x| (x - 293.15).abs() < 1e-8));
            }
        }
        let player = number(a, "player")?;
        ensure!((1..=u32::MAX as u64).contains(&life) && (1..=u32::MAX as u64).contains(&player));
        let sample = Self {
            tick: number(a, "tick")?,
            ack: number(a, "ack")?,
            inventory: number(a, "inventory")?,
            generation: number(a, "generation")?,
            source: number(a, "source")?,
            player,
            facts: json!({"life":life,"slots":a["slots"],"devices":persistent}),
            balance: Balance {
                coal,
                water,
                energy,
                moles,
                generator: devices[0]["enabled"]
                    .as_bool()
                    .context("generator switch")?,
                purifier: devices[2]["enabled"].as_bool().context("purifier switch")?,
                fuel: number(&devices[0], "stock")?,
                reserve: number(&devices[2], "stock")?,
            },
        };
        ensure!(sample.source > 0 && sample.generation > 0 && sample.ack <= u32::MAX as u64);
        Ok(sample)
    }

    pub fn follows(&self, prev: &Self, new_session: bool) -> Result<()> {
        ensure!(self.tick >= prev.tick && self.facts["life"] == prev.facts["life"]);
        if new_session {
            ensure!(self.generation > prev.generation && self.source != prev.source);
            ensure!(
                self.facts == prev.facts,
                "device or inventory changed on reopen"
            );
            return Ok(());
        }
        ensure!(
            self.source == prev.source
                && self.generation == prev.generation
                && self.player == prev.player
        );
        ensure!(self.ack >= prev.ack);
        let changed = self.facts["slots"] != prev.facts["slots"];
        ensure!(prev.inventory.checked_add(u64::from(changed)) == Some(self.inventory));
        // Automatic production advances the world revision. Only direct interaction advances individual device revisions.
        let now = self.balance.step()?;
        let before = prev.balance.step()?;
        ensure!(now == before || now == before + 1);
        let target = if now == before {
            None
        } else {
            Some(super::ledger::TARGETS[now - 1])
        };
        for i in 0..4 {
            let old = &prev.facts["devices"][i];
            let new = &self.facts["devices"][i];
            if target == Some(i as u64 + 1) {
                ensure!(number(new, "revision")? > number(old, "revision")?);
            } else {
                ensure!(
                    new["revision"] == old["revision"],
                    "unrelated device revision changed"
                );
            }
        }
        Ok(())
    }
}
