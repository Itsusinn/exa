//! Match the independent server audit input to the actual frame at each checkpoint.
use super::*;

pub(super) struct Book<'a> {
    lines: std::str::SplitTerminator<'a, char>,
    origin: &'a Origin,
    count: usize,
    previous: Value,
    last: Value,
    closed: u64,
    restored: Value,
}
pub(super) fn status(a: &Value, id: &str, s: &str) -> bool {
    a["devices"][id][4][0]
        .as_str()
        .is_some_and(|t| t.contains(s))
}
pub(super) fn off(a: &Value) -> bool {
    ["2", "6", "8"].into_iter().all(|id| {
        status(a, id, "供电不足")
            || id == "8"
                && status(a, "8", "库存已满")
                && a["balance"][2] == 64
                && a["devices"]["15"][1] == false
    })
}
pub(super) fn pumping(a: &Value) -> bool {
    status(a, "6", "取水中")
        && status(a, "8", "净水中")
        && a["devices"]["2"][4][1].as_f64().is_some_and(|x| x > 0.)
        && a["balance"][1].as_f64().is_some_and(|x| x > 1.)
        && a["balance"][2].as_u64().is_some_and(|x| x >= 4)
}

pub(super) fn devices(a: &Value) -> Result<()> {
    let facts = a["facts"].as_object().context("Missing equipment facts")?;
    let cut = a["inventory"] == 3;
    ensure!(facts.len() == if cut { 14 } else { 15 });
    let faces = a["faces"].as_object().context("Missing draw data")?;
    ensure!(faces.len() == facts.len());
    for (i, &(x, z, slot, ..)) in PLAN.iter().enumerate() {
        let mut id = i + 1;
        if id == 12 {
            if cut {
                continue;
            }
            if a["inventory"].as_u64().is_some_and(|r| r >= 4)
                || a["inventory"] == 0 && a["balance"][3] != 0
            {
                id = 16;
            }
        }
        let key = id.to_string();
        let d = &facts.get(&key).context("Missing device")?;
        ensure!(
            d.as_array().is_some_and(|t| t.len() == 15)
                && d[0] == ITEMS[slot]
                && d[2] == json!([x, 48, z])
                && d[3] == 0
        );
        let mask = match id {
            7 | 14 => 32,
            9 => 34,
            11 if cut => 32,
            11 => 34,
            10 | 13 => 2,
            12 | 16 => 18,
            _ => 0,
        };
        ensure!(
            faces.get(&key) == Some(&json!(mask)),
            "Device {id} wire mask changed"
        );
        if matches!(id, 1 | 2 | 3 | 5 | 6 | 8 | 15) {
            let sample = &a["devices"][key.as_str()];
            ensure!(
                sample[0] == d[1] && sample[1] == d[9] && sample[2] == d[11] && sample[3] == d[12]
            );
        }
        let utility = match id {
            8 => json!({"drinking_water":a["balance"][2]}),
            15 => json!({"fuel_mj":a["balance"][3]}),
            _ => Value::Null,
        };
        ensure!(d[14] == utility && d[10] == false && d[12] == false);
        if matches!(id, 1 | 5) {
            let volume = a["balance"][usize::from(id == 5)]
                .as_f64()
                .context("Missing tank volume")?;
            if volume > 0. {
                ensure!(
                    d[7].as_array().is_some_and(|v| v.len() == 1)
                        && d[7][0]["material"] == "icheme:water"
                );
                ensure!(
                    (d[7][0]["moles"].as_f64().context("Missing water amount")? * 0.01801528
                        - volume)
                        .abs()
                        < 1e-8
                );
                ensure!(d[8].as_f64().is_some_and(|e| e > 0.));
                continue;
            }
        }
        ensure!(d[7] == json!([]) && d[8] == 0);
    }
    Ok(())
}

fn inventory(i: usize, hammer: &str, a: &Value, row: &Value) -> Result<()> {
    let revision = match i {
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
        22.. => 1,
        _ => 2,
    };
    ensure!(a["inventory"] == revision && a["slot"] == selected);
    let slots = row["inventory_slots"]
        .as_array()
        .context("Missing inventory slots")?;
    ensure!(slots.len() == 36);
    let mut expected = vec![];
    for (j, c) in slots.iter().enumerate() {
        let (item, n) = match j {
            0 if i >= 17 => (
                "exa:drinking_water",
                if (18..=20).contains(&i) { 10 } else { 11 },
            ),
            1 => (ITEMS[1], 1),
            2 if i >= 21 => ("exa:ration", 1),
            3 if i >= 21 => ("exa:bandage", 2),
            4 => (ITEMS[4], 7),
            6 => (ITEMS[6], if matches!(i, 13 | 14) { 18 } else { 17 }),
            9 if i == 0 => (ITEMS[9], 1),
            14 if i < 2 => (ITEMS[14], 1),
            _ => {
                ensure!(c == &json!({}));
                continue;
            }
        };
        let mut slot = json!({"item_id":item,"quantity":n});
        let tool = if j == 1 {
            let hex = c["instance_id"].as_str().context("Missing tool identity")?;
            ensure!(hex.len() == 32 && hex.bytes().all(|b| b.is_ascii_hexdigit()));
            ensure!(sha256(&u128::from_str_radix(hex, 16)?.to_be_bytes()) == hammer);
            slot["instance_id"] = json!(hex);
            slot["durability"] = json!(13);
            slot["durability_max"] = json!(40);
            json!([hammer, 13])
        } else {
            Value::Null
        };
        ensure!(c == &slot, "Slot {j} mismatch");
        expected.push(json!([j, item, n, tool]));
    }
    ensure!(a["slots"] == json!(expected), "Incorrect frame inventory");
    Ok(())
}

fn accounting(i: usize, row: &Value, closed: u64) -> Result<u64> {
    let left = row["left_l"]
        .as_f64()
        .context("Missing left tank reading")?;
    let right = row["right_l"]
        .as_f64()
        .context("Missing right tank reading")?;
    let n = number(row, "produced")?;
    ensure!(
        n <= 64
            && number(row, "stock")?
                == n.checked_sub(if i >= 17 { 11 } else { 0 })
                    .context("Invalid claim")?
    );
    let pumped = right + 0.5 * n as f64;
    let total = left + pumped;
    let cycles = (total / 10.).round() as u64;
    ensure!(
        left >= 0. && right >= 0. && total < 7100. && (total - cycles as f64 * 10.).abs() < 1e-8
    );
    ensure!((i > 6 || cycles == 0) && (i > 10 || pumped == 0.));
    let loaded: u64 = match i {
        0 => 0,
        1 => 240_000_000,
        _ => 1_200_000_000,
    };
    let paid = loaded
        .checked_sub(number(row, "fuel_mj")?)
        .and_then(|v| v.checked_sub(cycles * 200_000 + n * 300_000))
        .context("Fuel deficit")?;
    if pumped == 0. {
        ensure!(paid == 0);
    } else {
        let excess = paid as f64 - pumped * 50_000.;
        ensure!(cycles > closed && (-1e-5..(cycles - closed) as f64 + 1e-5).contains(&excess));
    }
    Ok(cycles)
}

fn equipment(a: &Value, row: &Value) -> Result<()> {
    devices(a)?;
    let ds = row["devices"]
        .as_object()
        .context("Missing timeline equipment")?;
    ensure!(ds.len() == a["facts"].as_object().context("Missing devices")?.len());
    for (key, d) in ds {
        let id = key.parse::<usize>()?;
        ensure!((1..=16).contains(&id) && key == &id.to_string());
        let f = &a["facts"][key];
        ensure!(f.is_array());
        let kind = [0, 2, 3, 1, 0, 14, 13, 15, 13, 13, 13, 13, 13, 13, 12, 13][id - 1];
        let utility = if f[14].is_null() {
            json!({})
        } else {
            f[14].clone()
        };
        let reading = &d["reading"];
        if let Some(sample) = a["devices"].get(key) {
            let meter = if reading.is_null() {
                Value::Null
            } else {
                json!([reading["status"], reading["flow_m3_s"]])
            };
            ensure!(meter == sample[4]);
        }
        records::fields(
            d,
            &json!({"id":id,"kind":kind,"revision":f[1],"origin":f[2],"axis":f[3],"contents":f[7],
"internal_energy_j":f[8],"enabled":f[9],"unit_enabled":f[10],"opening":f[11],"pump_reversed":f[12],"utility":utility}),
        )?;
    }
    Ok(())
}

impl<'a> Book<'a> {
    pub fn new(rows: &'a [u8], origin: &'a Origin) -> Result<Self> {
        ensure!(rows.ends_with(b"\n") && rows.len() <= 2 << 20);
        Ok(Self {
            lines: std::str::from_utf8(rows)?.split_terminator('\n'),
            origin,
            count: 0,
            previous: Value::Null,
            last: Value::Null,
            closed: 0,
            restored: Value::Null,
        })
    }

    fn add(&mut self, label: &str, f: &Value) -> Result<()> {
        let i = self.count;
        let text = self.lines.next().context("Missing timeline row")?;
        ensure!(text.len() < 65536 && !text.contains('\r'));
        let row = records::parse(text)?;
        let a = &f["authority"];
        ensure!(row["uuid"]
            .as_str()
            .is_some_and(|s| s.as_bytes() == self.origin.construction[Path::new("client.uuid")]));
        ensure!(
            row["label"] == label
                && row["generation"] == f["generation"]
                && row["player_id"] == 1
                && row["life_generation"] == 1
                && row["hp"] == 100
        );
        let [x, y, z] = serde_json::from_value::<[f32; 3]>(a["position"].clone())?;
        ensure!(row["body_position"] == format!("({x}, {y}, {z})"));
        ensure!(
            row["elapsed_seconds"] == a["time"]
                && row["equipment_geometry_revision"] == a["geometry"]
        );
        ensure!(row["inventory_revision"] == a["inventory"] && row["selected_slot"] == a["slot"]);
        ensure!(
            a["balance"] == json!([row["left_l"], row["right_l"], row["stock"], row["fuel_mj"]])
        );
        ensure!(
            a["needs"]
                == json!([
                    row["needs_request"],
                    row["water"],
                    row["food"],
                    row["claim_in"]
                ])
                && a["feedback"] == row["needs_feedback"]
        );
        let request = match i {
            18 | 19 => 1,
            20 => 2,
            21 | 22 => 3,
            _ => 0,
        };
        ensure!(a["needs"][0] == request && (number(&row, "claim_in")? > 0) == (i >= 21));
        ensure!(
            row["profession"] == ""
                && row["skills"]
                    == json!([{"skill":"木工","xp":6,"selected":false},{"skill":"急救","xp":0,"selected":false},{"skill":"机械","xp":24,"selected":false}]),
            "Unexpected skills"
        );
        inventory(i, &self.origin.hammer, a, &row)?;
        equipment(a, &row)?;
        let cycles = accounting(i, &row, self.closed)?;
        if i == 10 {
            self.closed = cycles;
        }
        if i != 0 {
            let last = &self.previous;
            ensure!(
                number(&row, "ms")? > number(last, "ms")?
                    && number(&row, "elapsed_seconds")? >= number(last, "elapsed_seconds")?
            );
            ensure!(
                number(&row, "food")? <= number(last, "food")?
                    && (number(&row, "water")? > number(last, "water")?) == matches!(i, 18 | 20)
            );
            ensure!(
                i <= 2
                    || number(&row, "fuel_mj")? <= number(last, "fuel_mj")?
                        && number(&row, "produced")? >= number(last, "produced")?
            );
        }
        match i {
            0 => motion::settled(a, [30.5, 34.5])?,
            4 => ensure!(status(a, "6", "供电不足"), "Missing intake error"),
            5 => ensure!(status(a, "8", "原水不足"), "Missing purifier error"),
            8 | 10 => ensure!(a["devices"]["3"][2] == 0),
            9 => ensure!(a["devices"]["2"][1] == true),
            11 => ensure!(a["devices"]["3"][2] == 1),
            13 => ensure!(off(a) && number(&row, "stock")? < 64),
            14 => ensure!(self.last["facts"] == a["facts"] && self.last["balance"] == a["balance"]),
            15 => self.restored = a["balance"].clone(),
            16 => ensure!(number(&row, "produced")? > 11 && number(&row, "fuel_mj")? > 0),
            17 => {
                let mut fixed = self.last["facts"].clone();
                ensure!(
                    a["facts"]["8"][1].as_u64().context("Missing revision")?
                        > fixed["8"][1]
                            .as_u64()
                            .context("Missing previous revision")?
                );
                fixed["8"][1] = a["facts"]["8"][1].clone();
                fixed["8"][14]["drinking_water"] = row["stock"].clone();
                ensure!(fixed == a["facts"] && self.previous["produced"] == row["produced"]);
            }
            18.. => {
                ensure!(self.last["facts"] == a["facts"]);
                if i >= 23 {
                    motion::settled(a, [30.5, 34.5])?;
                }
            }
            _ => {}
        }
        self.count += 1;
        self.previous = row;
        self.last = a.clone();
        Ok(())
    }

    pub fn finish(mut self) -> Result<Value> {
        ensure!(self.count == 25 && self.lines.next().is_none());
        let r = self.previous;
        Ok(
            json!({"marks":25,"delivered":11,"produced":r["produced"],"remaining":r["stock"],
"left_l":r["left_l"],"right_l":r["right_l"],"fuel_mj":r["fuel_mj"],"restored":self.restored}),
        )
    }
}

impl Review<'_> {
    pub fn mark(&mut self, book: &mut Book<'_>, label: &str) -> Result<()> {
        let mut first = None;
        loop {
            let a = &self.f["authority"];
            if self.f["ready"] == true {
                let b = &a["balance"];
                let prev = &book.last["balance"];
                let volume = |v: &Value| v.as_f64().unwrap_or(-1.);
                let done = match label {
                    "no-load" | "unpowered" | "generator-off" | "outage" | "reopened" => {
                        ensure!(a["devices"]["15"][1] == matches!(label, "no-load" | "outage"));
                        if matches!(label, "generator-off" | "reopened") && !off(a) {
                            false
                        } else {
                            let time = number(a, "time")?;
                            let (start, facts) =
                                first.get_or_insert_with(|| (time, a["facts"].clone()));
                            ensure!(a["facts"] == *facts);
                            time >= *start + 2
                        }
                    }
                    "powered" => status(a, "6", "取水中") && volume(&b[0]) > 0.,
                    "closed-valve" => {
                        volume(&b[0]) >= 1350.
                            && volume(&b[0]) + 1e-8 >= volume(&prev[0]) + 50.
                            && status(a, "6", "取水中")
                    }
                    "pumping" => pumping(a),
                    "restored" => {
                        pumping(a)
                            && volume(&b[2]) >= volume(&prev[2]) + 2.
                            && volume(&b[3]) < volume(&prev[3])
                            && volume(&b[0]) + volume(&b[1]) > volume(&prev[0]) + volume(&prev[1])
                    }
                    _ => true,
                };
                if done {
                    return book.add(label, &self.f);
                }
            }
            self.more()?;
        }
    }
}

#[test]
fn reject_unpaid_production_and_duplicate_claim() -> Result<()> {
    let row = json!({"left_l":1450,"right_l":44,"produced":12,"stock":1,"fuel_mj":1_200_000_000u64-150*200_000-12*300_000-50*50_000});
    ensure!(accounting(17, &row, 135)? == 150);
    for k in ["stock", "produced", "left_l", "right_l", "fuel_mj"] {
        let mut bad = row.clone();
        bad[k] = json!(number(&row, k)? + 1);
        ensure!(accounting(17, &bad, 135).is_err());
    }
    Ok(())
}
