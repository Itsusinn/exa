//! Check layout, rays, devices and meters without using timestamps or digests as pixel evidence.
use super::*;
use ledger::{ITEMS, PLAN};

fn rect(v: &Value) -> Result<[f64; 4]> {
    let [x, y, u, b] = serde_json::from_value::<[f64; 4]>(v.clone())?;
    ensure!(x >= 0. && y >= 0. && x < u && y < b && u <= 1280. && b <= 800.);
    Ok([x, y, u, b])
}

pub(super) fn region<'a>(
    bytes: &'a [u8],
    bounds: &Value,
) -> Result<impl Iterator<Item = &'a [[u8; 4]]>> {
    let [x, y, u, v] = rect(bounds)?;
    let [w, h] = SIZE.map(|n| n as usize);
    ensure!(bytes.len() == w * h * 4);
    Ok(bytes
        .as_chunks::<4>()
        .0
        .chunks_exact(w)
        .take(v.ceil() as usize)
        .skip(y as usize)
        .map(move |line| &line[x as usize..u.ceil() as usize]))
}

pub(super) fn text(bytes: &[u8], bounds: &Value) -> Result<usize> {
    let mut ink = 0;
    let mut min = 255;
    let mut max = 0;
    for row in region(bytes, bounds)? {
        for &[r, g, b, _] in row {
            let light = (u16::from(r) + u16::from(g) + u16::from(b)) / 3;
            min = min.min(light);
            max = max.max(light);
            ink += usize::from(light > 110);
        }
    }
    ensure!(ink > 5 && max > min + 45, "insufficient text contrast");
    Ok(ink)
}

pub(super) fn toolbar(bytes: &[u8], shot: &Value) -> Result<Value> {
    let scale = shot["ppp"].as_f64().context("missing scale")?;
    ensure!((0.8..=1.5).contains(&scale));
    let slot = number(&shot["authority"], "slot")?;
    ensure!(slot < 9);
    let mut edges = [0usize; 9];
    for (i, count) in edges.iter_mut().enumerate() {
        let x = 640. + (i as f64 - 4.) * scale * 610. / 9.;
        let y = 800. - 68. * scale;
        let w = 25. * scale;
        let h = 4. * scale;
        for row in region(bytes, &json!([x - w, y - h, x + w, y + h]))? {
            *count += row
                .iter()
                .filter(|p| {
                    p[0].abs_diff(226) <= 1 && p[1].abs_diff(183) <= 1 && p[2].abs_diff(114) <= 1
                })
                .count();
        }
        ensure!(
            (*count >= 30) == (i as u64 == slot),
            "incorrect hotbar selection"
        );
    }
    let mut palette = std::collections::BTreeSet::new();
    for row in region(bytes, &json!([80, 160, 1200, 560]))?.step_by(7) {
        palette.extend(row.iter().step_by(7).copied());
    }
    ensure!(palette.len() >= 32);
    Ok(json!({"edges":edges,"colors":palette.len()}))
}

pub(super) fn label(hit: &Value) -> Result<[f64; 4]> {
    let bounds = rect(&hit["rect"])?;
    let [x, y, u, v] = rect(&hit["clip"])?;
    let [a, b, c, d] = bounds;
    ensure!(a >= x && b >= y && c <= u && d <= v);
    let rows = hit["rows"].as_array().context("missing text rows")?;
    ensure!((1..=16).contains(&rows.len()));
    let mut previous = y;
    for row in rows {
        let [l, t, r, h] = rect(row)?;
        ensure!(l >= x && t >= previous && r <= u && h <= v);
        previous = h;
    }
    Ok(bounds)
}

pub(super) const PREPARED: &str = "已在本地准备，尚未开工。请核对材料与工具，完成时才结算。";

pub(super) fn has_hud(f: &Value, prefix: &str) -> Result<bool> {
    Ok(f["layout"]["hud"]
        .as_array()
        .context("missing HUD")?
        .iter()
        .any(|h| h["text"].as_str().is_some_and(|s| s.starts_with(prefix))))
}

pub(super) fn hud(f: &Value, prefix: &str) -> Result<()> {
    let mut matches = f["layout"]["hud"]
        .as_array()
        .context("missing HUD")?
        .iter()
        .filter(|h| h["text"].as_str().is_some_and(|s| s.starts_with(prefix)));
    label(matches.next().context("missing HUD hint")?)?;
    ensure!(matches.next().is_none());
    Ok(())
}

pub(super) fn preview(f: &Value, id: usize) -> Result<()> {
    let (x, z, slot, adjacent, faces) = PLAN[id - 1];
    let a = &f["authority"];
    let [u, v, w] = serde_json::from_value::<[f64; 3]>(a["eye"].clone())?;
    let yaw = a["yaw"].as_f64().context("missing yaw")?;
    let pitch = a["pitch"].as_f64().context("missing pitch")?;
    let distance = (48. - v) / pitch.tan();
    ensure!(distance > 0. && (u + distance * yaw.sin() - x as f64 - 0.5).abs() < 0.001);
    ensure!((w - distance * yaw.cos() - z as f64 - 0.5).abs() < 0.001);
    ensure!(a["slot"] == slot && a["target"].is_null() && a["count"] == id - 1);
    let name = [
        "取水机",
        "石锤",
        "燃料发电机",
        "储罐",
        "管道",
        "阀门",
        "电缆",
        "泵",
        "净水器",
    ][slot];
    hud(f, &format!("{name} · 右键建造"))?;
    let water = match id {
        6 => Some("近区常压罐 #1 · 水源 (26, 47, 39)"),
        8 => Some("近区常压罐 #5 · 使用罐内原水"),
        _ => None,
    };
    let power = (adjacent >= 0).then(|| {
        let end = if slot == 6 || adjacent > 0 {
            "同网未见发电机。"
        } else {
            "未见接线，需与电缆面相邻。"
        };
        format!("近区推断（范围外接线未知，以服务端为准）· 相邻电缆 {adjacent} 段，{end}")
    });
    for hint in [water, power.as_deref()].into_iter().flatten() {
        hud(f, hint)?;
    }
    let floor = if matches!(z, 37 | 40) { 7 } else { 10 };
    ensure!(
        a["preview"]
            == json!({"origin":[x,48,z],"kind":ITEMS[slot],"faces":faces,
        "floor":floor,"water":water,"power":power})
    );
    let d = &f["drawing"];
    ensure!(number(d, "preview_parts")? > 0 && d["calls"][1].as_u64().is_some_and(|n| n > 0));
    Ok(())
}

pub(super) fn meters_ready(f: &Value) -> Result<bool> {
    let d = &f["drawing"];
    let rows = d["rows"]
        .as_array()
        .context("missing overview meter rows")?;
    ensure!(
        rows.len() <= 90
            && rows
                .iter()
                .all(|r| r[2].as_str().is_some_and(|s| s.len() <= 96))
    );
    let visible =
        f["stage"] == "TankLine" || (number(d, "labels")? > 0 && number(d, "glyphs")? > 0);
    Ok(visible
        && [
            json!([1, "Tag", "TK  常压罐  #1"]),
            json!([5, "Tag", "TK  常压罐  #5"]),
            json!([1, "Quantity", "液量  0.0%"]),
            json!([5, "Quantity", "液量  0.0%"]),
            json!([2, "Control", "已关闭"]),
            json!([3, "Control", "开度  100.0%"]),
        ]
        .iter()
        .all(|item| rows.contains(item)))
}

#[test]
fn back_faces_only_exempt_glyphs() -> Result<()> {
    let mut f = json!({"stage":"TankLine","drawing":{"labels":0,"glyphs":0,"rows":[
        [1,"Tag","TK  常压罐  #1"],[5,"Tag","TK  常压罐  #5"],
        [1,"Quantity","液量  0.0%"],[5,"Quantity","液量  无读数"],
        [2,"Control","已关闭"],[3,"Control","开度  100.0%"]]}});
    assert!(!meters_ready(&f)?);
    f["drawing"]["rows"][3][2] = json!("液量  0.0%");
    assert!(meters_ready(&f)?);
    f["stage"] = json!("Front");
    assert!(!meters_ready(&f)?);
    f["drawing"]["labels"] = json!(16);
    f["drawing"]["glyphs"] = json!(120);
    assert!(meters_ready(&f)?);
    f["drawing"]["rows"][3][0] = json!(1);
    assert!(!meters_ready(&f)?);
    Ok(())
}

pub(super) fn checkpoint(f: &Value) -> Result<()> {
    let d = &f["drawing"];
    let n = number(&f["authority"], "count")?;
    ensure!(d["devices"] == n);
    if n > 0 {
        ensure!(number(d, "solid_parts")? > 0 && d["calls"][0].as_u64().is_some_and(|v| v > 0));
    }
    if f["stage"] == "Start" {
        hud(f, PREPARED)?;
    } else if f["stage"] == "Progress" {
        let c = &f["authority"]["craft"];
        ensure!(c["event"] == "Started" && c["active"][0] == c["request"]);
        hud(f, &format!("行动 #{}　", number(c, "request")?))?;
    }
    if matches!(
        f["stage"].as_str(),
        Some("Wired" | "Front" | "East" | "Shutdown" | "Reopened")
    ) {
        ensure!(n == 15 && number(d, "labels")? > 0 && number(d, "glyphs")? > 0);
    }
    if f["readback"] == true {
        let rows = d["rows"].as_array().context("missing meter rows")?;
        ensure!(
            rows.len() <= 90
                && rows.iter().all(|r| r[2]
                    .as_str()
                    .is_some_and(|t| !t.is_empty() && t.len() <= 96))
        );
        for (id, tag, role, value) in [
            (1, "TK  常压罐", "Quantity", "液量  0.0%"),
            (2, "P  输送泵", "Control", "已关闭"),
            (3, "FV  调节阀", "Control", "开度  100.0%"),
            (5, "TK  常压罐", "Quantity", "液量  0.0%"),
        ] {
            if id <= n {
                ensure!(rows.contains(&json!([id, "Tag", format!("{tag}  #{id}")])));
                ensure!(rows.contains(&json!([id, role, value])));
            }
        }
        if number(d, "labels")? > 0 {
            if f["stage"] == "Preview" {
                // Background meters can straddle the viewport during placement.
                let [x, y, u, v] = serde_json::from_value::<[f64; 4]>(d["bounds"].clone())?;
                ensure!(x.max(0.) < u.min(1280.) && y.max(0.) < v.min(800.));
            } else {
                rect(&d["bounds"])?;
            }
            ensure!(number(d, "glyphs")? > 0);
        }
    }
    Ok(())
}

pub(super) fn overview_target(stage: &str) -> [f64; 3] {
    let x = match stage {
        "Shutdown" => 29.6,
        "Reopened" => 31.4,
        _ => 30.5,
    };
    [x, 48.8, 40.]
}

// Project from the current camera at the default vertical field of view of 72 degrees.
fn project(a: &Value, point: [f64; 3]) -> Result<[f64; 2]> {
    let eye = serde_json::from_value::<[f64; 3]>(a["eye"].clone())?;
    let [x, y, z] = std::array::from_fn(|i| point[i] - eye[i]);
    let (s, c) = a["yaw"].as_f64().context("missing yaw")?.sin_cos();
    let (p, q) = a["pitch"].as_f64().context("missing pitch")?.sin_cos();
    let forward = x * s - z * c;
    let depth = forward * q + y * p;
    ensure!(depth > 0.);
    let scale = 400. / 36_f64.to_radians().tan() / depth;
    Ok([
        640. + scale * (x * c + z * s),
        400. - scale * (y * q - forward * p),
    ])
}

// The profile fixes physical size and scale. Require the active tab, recipe title,
// and action controls independently of the logged text bounds.
fn craft_pixels(bytes: &[u8], shot: &Value) -> Result<Value> {
    let gold =
        |p: &[u8; 4]| p[0].abs_diff(226) <= 4 && p[1].abs_diff(183) <= 4 && p[2].abs_diff(114) <= 4;
    let count = |bounds: [u32; 4]| -> Result<usize> {
        Ok(region(bytes, &json!(bounds))?
            .flatten()
            .filter(|p| gold(p))
            .count())
    };
    let craft = count([20, 123, 104, 157])?;
    let dismantle = count([125, 123, 199, 157])?;
    ensure!(count([475, 201, 655, 232])? > 180);
    if shot["stage"] == "Start" {
        ensure!(craft == 0 && dismantle > 1300);
        ensure!(count([580, 405, 1220, 440])? > 21000);
        return Ok(json!({"dismantle":dismantle}));
    }
    ensure!(craft > 1500 && dismantle == 0);
    let receipt = region(bytes, &json!([475, 294, 840, 321]))?
        .flatten()
        .filter(|p| p[1] > 160 && p[1] > p[0].saturating_add(40) && p[2] > 130)
        .count();
    let cancel = region(bytes, &json!([480, 338, 570, 365]))?
        .flatten()
        .filter(|p| p[0] > 190 && p[0] > p[1].saturating_add(60))
        .count();
    ensure!(receipt > 150 && cancel > 75);
    let right = match number(shot, "job")? {
        6 => 558,
        13 => 630,
        15 => 582,
        _ => anyhow::bail!("unexpected progress shot"),
    };
    ensure!(count([475, 402, right, 431])? > 130);
    ensure!(
        count([right - 7, 402, right + 3, 431])? > 10 && count([right + 4, 402, 760, 431])? == 0
    );
    Ok(json!({"title_end":right,"receipt":receipt,"cancel":cancel}))
}

// Independently reconstruct the two 2 m tank panel centres. Require dark backing,
// bright label strokes and adjacent blue steel on each projected panel.
fn tank_panels(bytes: &[u8], a: &Value) -> Result<Value> {
    let mut panels = Vec::new();
    for origin in [27., 32.] {
        let sine = 0.48_f64 / 0.87;
        let [x, y] = project(
            a,
            [
                origin + 1. + 0.88 * sine,
                49.61,
                41. - 0.88 * (1. - sine * sine).sqrt(),
            ],
        )?;
        let mut dark = 0;
        let mut bright = 0;
        let mut steel = 0;
        for (j, row) in region(bytes, &json!([x - 21., y - 15., x + 21., y + 15.]))?.enumerate() {
            for (i, &[r, g, b, _]) in row.iter().enumerate() {
                if (14..=28).contains(&i) && (4..=26).contains(&j) {
                    dark += usize::from(r < 55 && g < 70 && b < 80);
                    bright += usize::from(r > 185 && g > 150 && b > 85);
                }
                steel +=
                    usize::from(r > 120 && b > r.saturating_add(25) && g > r.saturating_add(10));
            }
        }
        ensure!(
            dark >= 140 && bright >= 2 && steel >= 30,
            "tank at {origin}: panel ({x},{y}) dark={dark} ink={bright} steel={steel}"
        );
        panels.push(json!({"dark":dark,"ink":bright,"steel":steel}));
    }
    Ok(Value::Array(panels))
}

pub(super) fn pixels(bytes: &[u8], shot: &Value) -> Result<Value> {
    let mut metrics = json!({});
    let mut ink = 0;
    for item in shot["layout"]["hud"].as_array().context("missing HUD")? {
        label(item)?;
        for row in item["rows"].as_array().context("missing text rows")? {
            ink += text(bytes, row)?;
        }
    }
    metrics["ink"] = json!(ink);
    if shot["layout"]["panel"] == "Craft" {
        ensure!(ink > 5);
        metrics["craft"] = craft_pixels(bytes, shot)?;
        let hit = &shot["layout"]["hit"];
        if !hit.is_null() {
            label(hit)?;
            text(bytes, &hit["rect"])?;
        }
        return Ok(metrics);
    }
    metrics["toolbar"] = toolbar(bytes, shot)?;
    let a = &shot["authority"];
    if shot["stage"] == "Preview" {
        let [x, y, z] = serde_json::from_value::<[f64; 3]>(a["preview"]["origin"].clone())?;
        let [u, v] = project(a, [x + 0.5, y + 0.5, z + 0.5])?;
        let mut green = 0;
        let mut red = 0;
        for &[r, g, b, _] in
            region(bytes, &json!([u - 100., v - 100., u + 100., v + 100.]))?.flatten()
        {
            green += usize::from(g > 95 && g > r.saturating_add(40) && g > b.saturating_add(15));
            red += usize::from(r > 100 && r > g.saturating_add(45) && r > b.saturating_add(45));
        }
        ensure!(green > 100 && green > red);
        metrics["green"] = json!(green);
    } else {
        let [x, y] = project(
            a,
            overview_target(shot["stage"].as_str().context("missing stage")?),
        )?;
        ensure!((x - 640.).hypot(y - 400.) < 0.1);
        if shot["stage"] != "TankLine" {
            metrics["panels"] = tank_panels(bytes, a)?;
            let empty = region(bytes, &json!([438, 741, 504, 782]))?
                .flatten()
                .all(|p| p[0] < 80 && p[1] < 80 && p[2] < 80);
            ensure!(empty, "occupied generator slot");
        }
        let mut visible = 0;
        for &(u, v, slot, _, _) in &PLAN[..number(a, "count")? as usize] {
            let h = if slot == 3 { 49.5 } else { 48.5 };
            let Ok([x, y]) = project(a, [u as f64 + 0.5, h, v as f64 + 0.5]) else {
                continue;
            };
            if (30.0..1250.).contains(&x) && (110.0..660.).contains(&y) {
                let area = json!([x - 24., y - 24., x + 24., y + 24.]);
                let mut shades = [false; 256];
                for pixel in region(bytes, &area)?.flatten() {
                    shades[pixel[1] as usize] = true;
                }
                visible += usize::from(shades.into_iter().filter(|v| *v).count() >= 12);
            }
        }
        ensure!(visible >= 2);
        metrics["projected_contrast"] = json!(visible);
    }
    Ok(metrics)
}
