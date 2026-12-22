//! Check diagrams, visible text bounds, loss colour and output digits without using hashes.
use super::*;

fn rect(v: &Value) -> Result<[f64; 4]> {
    let [x, y, u, b] = serde_json::from_value::<[f64; 4]>(v.clone())?;
    ensure!(x >= 0. && y >= 0. && x < u && y < b && u <= 1280. && b <= 800.);
    Ok([x, y, u, b])
}

fn region<'a>(bytes: &'a [u8], bounds: &Value) -> Result<impl Iterator<Item = &'a [[u8; 4]]>> {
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

fn text(bytes: &[u8], bounds: &Value) -> Result<usize> {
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

const ACCENT: [u8; 3] = [226, 183, 114];
const GOOD: [u8; 3] = [138, 203, 174];
const DANGER: [u8; 3] = [250, 153, 132];

fn color(bytes: &[u8], bounds: &Value, rgb: [u8; 3]) -> Result<usize> {
    Ok(region(bytes, bounds)?
        .flatten()
        .filter(|p| (0..3).all(|k| p[k].abs_diff(rgb[k]) <= 2))
        .count())
}

fn toolbar(bytes: &[u8], shot: &Value) -> Result<Value> {
    let scale = shot["ppp"].as_f64().context("image scale")?;
    ensure!((0.8..=1.5).contains(&scale));
    let slot = number(shot, "slot")?;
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

// Spaces isolate the claimable water count. Locate the glyph before inspecting strokes.
fn digit(bytes: &[u8], bounds: &Value) -> Result<u8> {
    let rows: Vec<_> = region(bytes, bounds)?.collect();
    let light = |x: usize, y: usize| rows[y][x][0].min(rows[y][x][1]);
    let w = rows[0].len();
    let h = rows.len();
    let middle = w * 4 / 5;
    let blank = |x: &usize| (0..h).all(|y| light(*x, y) <= 120);
    let left = (0..middle).rev().find(blank).context("left digit edge")? + 1;
    let right = (middle + 1..w).find(blank).context("right digit edge")?;
    let width = right - left;
    ensure!(width >= 7 && (5 * w..=8 * w).contains(&(100 * width)));
    ensure!((158 * w..=163 * w).contains(&(100 * (left + right))));
    let marked = |y: &usize| (left..right).any(|x| light(x, *y) > 120);
    let top = (0..h).find(marked).context("top digit edge")?;
    let bottom = (0..h).rev().find(marked).context("bottom digit edge")?;
    let height = bottom - top + 1;
    ensure!((55 * h..=73 * h).contains(&(100 * height)));
    ensure!((90 * h..=110 * h).contains(&(100 * (top + bottom + 1))));
    ensure!((top..=bottom).all(|y| marked(&y)), "broken digit stroke");

    // Check arcs and vertical strokes by relative height. Grey edges alone cannot form a stroke.
    let band = |a: usize, b: usize| top + height * a / 100..=top + height * b / 100;
    let strong = |y, a, b| (a..b).filter(|&x| light(x, y) >= 175).count();
    for cap in [band(0, 20), band(80, 99)] {
        ensure!(cap.filter(|&y| strong(y, left, right) >= width / 2).count() >= 2);
    }
    let side = |a, b, x, end| -> Result<bool> {
        if band(a, b).all(|y| (x..end).all(|i| light(i, y) <= 120)) {
            return Ok(false);
        }
        ensure!(band(a, b).all(|y| strong(y, x, end) >= (width / 5).max(2)));
        Ok(true)
    };
    let edge = width * 2 / 5;
    let upper_left = side(26, 34, left, left + edge)?;
    let upper_right = side(26, 34, right - edge, right)?;
    let lower_left = side(65, 73, left, left + edge)?;
    ensure!(side(65, 73, right - edge, right)?);

    // Use a narrow central band to avoid the sides of zero. Reject specks, partial bars and conflicting features.
    let core = left + edge..right - edge;
    let hollow = band(36, 56).all(|y| core.clone().all(|x| light(x, y) <= 120));
    let bar = band(36, 56)
        .filter(|&y| core.clone().all(|x| light(x, y) >= 175))
        .count()
        >= 2;
    match (upper_left, upper_right, lower_left, hollow, bar) {
        (true, true, true, true, false) => Ok(0),
        (false, true, false, false, true) => Ok(3),
        (true, false, true, false, true) => Ok(6),
        _ => anyhow::bail!("incorrect output digit strokes"),
    }
}

#[cfg(test)]
#[path = "digits.rs"]
mod digits;

fn diagram(bytes: &[u8], boxes: &Value, scale: f64, label: &str, water: bool) -> Result<()> {
    let [x, _, _, _] = rect(&boxes["设备检查"])?;
    let [_, top, _, _] = rect(&boxes[label])?;
    let cx = x + 68. * scale;
    let cy = top + 68. * scale;
    let patch = |y: f64, w: f64, h: f64| {
        json!([
            cx - w * scale,
            cy + (y - h) * scale,
            cx + w * scale,
            cy + (y + h) * scale
        ])
    };
    if water {
        for offset in [-18., -6., 6., 18.] {
            ensure!(
                color(bytes, &patch(offset, 23., 3.), GOOD)? > 24,
                "missing filter"
            );
        }
    } else {
        ensure!(
            color(bytes, &patch(0., 16., 28.), ACCENT)? > 40,
            "missing power symbol"
        );
    }
    Ok(())
}

pub(super) fn check(bytes: &[u8], name: &str, shot: &Value) -> Result<Value> {
    let scale = shot["ppp"].as_f64().context("scale")?;
    ensure!((0.8..=1.5).contains(&scale));
    let b = &shot["boxes"];
    let mut result = json!({});
    for &key in panel::labels(name)? {
        result["ink"][key] =
            json!(text(bytes, &b[key]).with_context(|| format!("invisible {key}"))?);
    }
    if name == "hud.png" {
        result["toolbar"] = toolbar(bytes, shot)?;
        return Ok(result);
    }
    ensure!(
        color(bytes, &b["设备检查"], [241, 240, 233])? > 50,
        "Inspection title lacks bright text"
    );
    ensure!(
        color(bytes, &b["设备检查"], [20, 28, 29])? > 100,
        "Inspection title lacks a dark background"
    );
    for key in ["summary", "exact", "rejected"] {
        if let Some(bounds) = b.get(key) {
            ensure!(
                color(bytes, bounds, DANGER)? > 12,
                "missing warning colour on loss or rejection"
            );
        }
    }
    // Match label width to reject a different batch button.
    for (key, bounds) in b.as_object().context("layout")? {
        if key.starts_with("整批领取 ")
            || matches!(
                key.as_str(),
                "装入第 12 格 × 1"
                    | "确认排空"
                    | "确认弃置"
                    | "取消"
                    | "启动"
                    | "停机"
                    | "展开详情"
                    | "收起详情"
                    | "64 份"
                    | "第 1 格"
                    | "第 12 格"
                    | "已选12"
            )
        {
            let [x, y, u, v] = rect(bounds)?;
            let w = (u - x).min(18. * scale) * 0.8;
            text(bytes, &json!([x, y, x + w, v]))?;
            text(bytes, &json!([u - w, y, u, v]))?;
            // The button owns the row. Reject white strokes outside the label.
            let right = (u + 20. * scale).min(1280.);
            if right > u + 3. * scale {
                ensure!(
                    color(
                        bytes,
                        &json!([u + 3. * scale, y, right, v]),
                        [241, 240, 233]
                    )? < 4,
                    "unexpected button label length"
                );
            }
        }
    }
    match name {
        "shortage.png" | "rejected.png" | "produced.png" | "claimed.png" | "reserve.png" => {
            let expected = match name {
                "produced.png" => 6,
                "claimed.png" | "reserve.png" => 3,
                _ => 0,
            };
            let label = format!("饮用水　可取 {expected} 份");
            diagram(bytes, b, scale, &label, true)?;
            let number = digit(bytes, &b[&label])?;
            ensure!(number == expected);
            result["servings"] = json!(number);
            let [x, y, _, _] = rect(&b["设备检查"])?;
            let warnings = color(bytes, &json!([x, y, 1280. - x, 800. - y]), DANGER)?;
            ensure!(
                (warnings > 12) == (name == "rejected.png"),
                "misplaced rejection message"
            );
        }
        "fuel.png" | "loaded.png" | "reopen.png" => {
            let label = if name == "loaded.png" {
                "燃料余量　960 kJ"
            } else {
                "燃料余量　0 J"
            };
            diagram(bytes, b, scale, label, false)?;
            let [x, y, u, v] = rect(&b[label])?;
            text(bytes, &json!([u - 15. * scale, y, u, v]))?;
            ensure!(
                color(
                    bytes,
                    &json!([u + 2. * scale, y, u + 28. * scale, v]),
                    [241, 240, 233]
                )? < 4,
                "incorrect fuel balance width"
            );
            let warn = &b["弃置燃料…"];
            if !warn.is_null() {
                let [_, top, _, _] = rect(warn)?;
                let [left, _, _, _] = rect(&b["设备检查"])?;
                ensure!(
                    color(
                        bytes,
                        &json!([left, top - 45. * scale, x + 200. * scale, top]),
                        DANGER
                    )? > 12,
                    "misplaced discard prompt"
                );
            }
        }
        "drain.png" => {
            let [x, _, _, v] = rect(&b["展开详情"])?;
            let bottom = (v + 65. * scale).min(800.);
            ensure!(bottom - v > 24. * scale);
            ensure!(
                color(
                    bytes,
                    &json!([x, v + 12. * scale, x + 230. * scale, bottom]),
                    [241, 240, 233]
                )? < 8,
                "drain confirmation already shows details"
            );
        }
        "details.png" => {
            let [_, _, _, bottom] = rect(&b["moles"])?;
            let [_, top, _, _] = rect(&b["energy"])?;
            ensure!(top + 1. >= bottom);
        }
        "discard.png" => ensure!(color(bytes, &b["summary"], DANGER)? > 30),
        _ => anyhow::bail!("unknown inspection image"),
    }
    Ok(result)
}
