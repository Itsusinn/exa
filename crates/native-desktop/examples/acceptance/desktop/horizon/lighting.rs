//! Reconstruct the lifetime of the camera-local irradiance map across presentations.
use super::*;

pub(super) fn check(row: &Value, prior: &Value) -> Result<()> {
    let world = row["flow"] == "World";
    let v = &row["terrain"]["lighting"];
    ensure!(
        v["contacts"] == world && v["reflections"] == world,
        "Unexpected screen lighting passes"
    );
    let destination = v["destination"]
        .as_bool()
        .context("Missing destination status")?;
    let age = number(v, "frame")?;
    let uploads = number(v, "uploads")?;
    let blend = scalar(&v["blend"])?;
    let expected = 1. - (1. - age.saturating_sub(1).min(36) as f64 / 36.).powi(2);
    ensure!((blend - expected).abs() < 1e-6 && uploads <= 392);
    let a: [u64; 4] = serde_json::from_value(v["terrain"].clone())?;
    let b: [u64; 4] = serde_json::from_value(v["foliage"].clone())?;
    ensure!(a.into_iter().all(|n| n <= 2048) && b.into_iter().all(|n| n <= 512));
    if !world {
        ensure!(!destination && a == [0; 4] && b == [0; 4]);
        ensure!(
            age == 0
                && uploads == 0
                && v["samples"] == 0
                && v["layers"] == 0
                && v["resolution"] == 0
        );
        return Ok(());
    }
    ensure!(v["samples"] == 4 && v["layers"] == 4 && v["resolution"] == 1536);
    if destination {
        ensure!(age > 0 && row["near"] == 392 && row["pending"] == 0 && row["columns"] == 49);
    }
    let read = |r: &Value| -> Result<[f32; 3]> {
        let feet: [f32; 3] = serde_json::from_value(r["view"]["feet"].clone())?;
        ensure!(feet.iter().all(|p| p.is_finite()));
        Ok(feet)
    };
    let feet = read(row)?;
    let same = prior["flow"] == "World"
        && prior["generation"] == row["generation"]
        && prior["source"] == row["source"];
    if same {
        let d = read(prior)?
            .into_iter()
            .zip(feet)
            .map(|(a, b)| (a - b).powi(2))
            .sum::<f32>();
        let prev = number(&prior["terrain"]["lighting"], "frame")?;
        if d < 256. && prev > 0 {
            ensure!(
                prev.checked_add(1) == Some(age),
                "Lost local lighting history"
            );
            return Ok(());
        }
    }
    ensure!(age <= 1, "History from another destination");
    if age == 1 {
        ensure!(uploads == 392 && destination);
    } else {
        ensure!(uploads == 0);
    }
    Ok(())
}

pub(super) fn settled(row: &Value) -> Result<()> {
    let v = &row["terrain"]["lighting"];
    ensure!(
        v["contacts"] == true
            && v["reflections"] == true
            && number(v, "frame")? >= 37
            && v["destination"] == true
            && scalar(&v["blend"])? == 1.
            && v["uploads"] == 0
    );
    ensure!(v["samples"] == 4 && v["layers"] == 4 && v["resolution"] == 1536);
    for key in ["terrain", "foliage"] {
        let calls: [u64; 4] = serde_json::from_value(v[key].clone())?;
        ensure!(calls[3] > 0 && calls.iter().all(|&n| n <= 2048));
    }
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;
    fn row(age: u64, x: f32, ready: bool) -> Value {
        let blend = 1. - (1. - (age.saturating_sub(1) as f64 / 36.).min(1.)).powi(2);
        json!({"flow":"World","generation":3,"source":7,"view":{"feet":[x,42.,0.]},
        "near":if ready{392}else{389},"columns":49,"pending":if ready{0}else{3},
        "terrain":{"lighting":{"contacts":true,"reflections":true,"samples":4,"resolution":1536,"layers":4,"destination":ready,
            "frame":age,"blend":blend,"uploads":if age==1 {392}else{0},"terrain":[1,3,6,8],"foliage":[0,1,1,2]}}})
    }
    #[test]
    fn distinguish_a_column_crossing_from_a_cut_or_reopen() -> Result<()> {
        let start = row(1, -191.5, true);
        let wait = row(0, -191.5, false);
        check(&wait, &Value::Null)?;
        check(&start, &wait)?;
        check(&row(2, -192.1, false), &start)?;
        ensure!(check(&row(1, -192.1, true), &start).is_err());
        ensure!(check(&row(2, -175.5, true), &start).is_err());
        check(&row(0, -175.5, false), &start)?;
        check(&row(1, -175.5, true), &start)?;
        let mut next = row(2, -191.5, true);
        next["source"] = json!(8);
        ensure!(check(&next, &start).is_err());
        for (key, value) in [
            ("frame", json!(2)),
            ("uploads", json!(391)),
            ("destination", json!(false)),
            ("blend", json!(1)),
            ("contacts", Value::Null),
            ("reflections", json!(false)),
        ] {
            let mut forged = start.clone();
            forged["terrain"]["lighting"][key] = value;
            ensure!(check(&forged, &wait).is_err());
        }
        Ok(())
    }
}
