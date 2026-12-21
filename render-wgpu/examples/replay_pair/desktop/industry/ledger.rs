//! Reconcile authoritative snapshots before and after placement and control independently.
use super::*;

pub(super) fn stock(a: &Value, issued: bool) -> Result<()> {
    let total = if issued { 2 } else { 0 };
    for (key, count) in [("tank", "tank_count"), ("pump", "pump_count")] {
        let device = a.get(key).context("missing device state")?;
        ensure!(device.is_null() || device.is_object());
        let placed = u64::from(!device.is_null());
        ensure!(
            number(a, count)?.checked_add(placed) == Some(total),
            "kit or placement debit mismatch"
        );
        if placed == 1 {
            ensure!(number(device, "id")? > 0);
            number(device, "revision")?;
        }
    }
    if !a["tank"].is_null() {
        ensure!(a["tank"]["diameter"] == 3 && a["tank"]["height"] == 4);
    }
    if !a["pump"].is_null() {
        ensure!(a["pump"]["id"] != a["tank"]["id"]);
        ensure!(a["pump"]["running"].is_boolean());
    }
    Ok(())
}

pub(super) fn controlled(before: &Value, after: &Value) -> Result<()> {
    stock(before, true)?;
    stock(after, true)?;
    let mut expected = before["pump"].clone();
    let revision = number(&expected, "revision")?;
    ensure!(expected["running"] == false);
    ensure!(number(&after["pump"], "revision")? > revision);
    expected["running"] = json!(true);
    expected["revision"] = after["pump"]["revision"].clone();
    ensure!(
        expected == after["pump"],
        "control receipt changed pump identity or dimensions"
    );
    Ok(())
}

pub(super) fn restored(before: &Value, after: &Value) -> Result<()> {
    stock(before, true)?;
    stock(after, true)?;
    ensure!(before["pump"]["running"] == true && before["tank"].is_object());
    for key in ["tank", "pump"] {
        ensure!(
            before[key] == after[key],
            "device or control state lost on reopen"
        );
    }
    Ok(())
}

pub(super) fn readings(a: &Value) -> Result<()> {
    let r = &a["readings"];
    let capacity = std::f64::consts::PI * 1.4 * 1.4 * 3.8;
    for value in [&r["capacity_m3"], &r["liquid_m3"][1]] {
        ensure!(value.as_f64().is_some_and(|n| (n - capacity).abs() < 1e-8));
    }
    ensure!(r["liquid_m3"][0] == 0 && r["pressure_pa"] == 101325);
    Ok(())
}

#[derive(Default)]
pub(super) struct Book {
    pub last: Value,
    pub stopped: Value,
    pub saved: bool,
}

impl Book {
    pub fn observe(&mut self, f: &Value, round: u64) -> Result<()> {
        let i = &f["industry"];
        let stage = f["stage"].as_str().context("stage")?;
        if stage == "Saved" && f["layout"]["boxes"].get("saved").is_some() {
            self.saved = true;
        }
        let file = i.get("file").context("design file state")?;
        if self.saved {
            ensure!(file == &document(6)["design"]);
        } else {
            ensure!(file.is_null());
        }
        if f["flow"] != "World" {
            return Ok(());
        }
        let a = &f["authority"];
        ensure!(a.as_object().is_some_and(|m| m.len() == 16));
        ensure!(a["generation"] == 3 * round - 1 && a["source"] == round);
        ensure!(number(a, "player")? > 0 && number(a, "slot")? < 9);
        let tick = number(a, "tick")?;
        let ack = number(a, "ack")?;
        let inventory = number(a, "inventory")?;
        let [x, _, z] = serde_json::from_value::<[f64; 3]>(a["position"].clone())?;
        let old = &self.last;
        if !old.is_null() {
            ensure!(a["player"] == old["player"] && tick >= number(old, "tick")?);
            ensure!(ack >= number(old, "ack")? && inventory >= number(old, "inventory")?);
            let [u, _, v] = serde_json::from_value::<[f64; 3]>(old["position"].clone())?;
            ensure!(
                (x - u).hypot(z - v) < 1e-5,
                "movement during UI interaction"
            );
            if inventory != number(old, "inventory")? {
                ensure!(matches!(stage, "Kit" | "Placed(0)" | "Placed(1)"));
                ensure!(inventory - number(old, "inventory")? == 1);
            }
            for (key, allowed) in [("tank_count", "Placed(0)"), ("pump_count", "Placed(1)")] {
                if a[key] != old[key] {
                    ensure!(inventory != number(old, "inventory")?);
                    ensure!(
                        stage == "Kit" && old[key] == 0 && a[key] == 2
                            || stage == allowed && old[key] == 2 && a[key] == 1
                    );
                }
            }
            if old["slot"] != a["slot"] {
                ensure!(matches!(
                    stage,
                    "Selected(0)" | "Selected(1)" | "Selected(2)" | "MeterSlot"
                ));
                if stage == "MeterSlot" {
                    ensure!(a["slot"] == old["slots"][2]);
                }
            }
            if !old["kit"].is_null() {
                ensure!(a["kit"] == old["kit"] && a["slots"] == old["slots"]);
            } else if !a["kit"].is_null() {
                ensure!(stage == "Kit" && round == 1);
            }
            if a["tank"] != old["tank"] {
                ensure!(stage == "Placed(0)" && old["tank"].is_null());
            }
            if a["pump"] != old["pump"] {
                if old["pump"].is_null() {
                    ensure!(stage == "Placed(1)" && a["pump"]["running"] == false);
                } else {
                    ensure!(stage == "Control");
                    controlled(old, a)?;
                }
            }
        }
        if stage == "Enter" && !frame::ready(f) {
            return Ok(());
        }
        let issued = round == 2 || !a["kit"].is_null();
        if round == 2 {
            ensure!(a["kit"].is_null() && i["column"].is_null());
            ensure!(tick >= number(&self.stopped, "tick")?);
            restored(&self.stopped, a)?;
        } else if issued {
            ensure!(number(a, "kit")? <= tick);
        }
        let drawing = &i["drawing"];
        if !matches!(stage, "Kit" | "Placed(0)" | "Placed(1)") {
            stock(a, issued)?;
            ensure!(a["column_count"] == u64::from(issued));
            let count = u64::from(a["tank"].is_object()) + u64::from(a["pump"].is_object());
            ensure!(drawing["devices"] == count);
            if count != 0 {
                ensure!(number(drawing, "solid_parts")? > 0);
            }
        }
        if issued {
            let [t, p, c] = serde_json::from_value::<[u8; 3]>(a["slots"].clone())?;
            ensure!(t < 9 && p < 9 && c < 9 && t != p && p != c && t != c);
        }
        self.last = a.clone();
        Ok(())
    }
}
