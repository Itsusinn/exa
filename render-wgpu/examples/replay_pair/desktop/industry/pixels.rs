//! Check pixels in projected text mesh bounds. Encoded glyph counts alone cannot prove visibility.
use super::*;

pub(super) fn meter_rows(drawing: &Value, id: u64) -> Result<()> {
    ensure!(id > 0 && drawing["devices"] == 1);
    ensure!(
        number(drawing, "solid_parts")? > 0 && drawing["calls"][0].as_u64().is_some_and(|n| n > 0)
    );
    // No feed. Subtract 0.1 m from the radius and reserve 0.2 m at the top. Level stays below the outlet.
    let capacity = std::f64::consts::PI * 1.4 * 1.4 * 3.8;
    let pressure = 101325_f64 / 1000.;
    let expected = json!([
        [id, "Tag", format!("TK  常压罐  #{id}")],
        [id, "Quantity", "液量  0.0%"],
        [id, "Volume", format!("0.000 / {capacity:.3} m³")],
        [id, "Pressure", format!("绝压  {pressure:.2} kPa")],
        [id, "Range", "显示 0–200 kPa"]
    ]);
    ensure!(
        drawing["rows"] == expected,
        "empty tank identity or reading mismatch"
    );
    ensure!(drawing["labels"] == 5 && number(drawing, "glyphs")? >= 25);
    serde_json::from_value::<[f64; 3]>(drawing["meter"].clone())?;
    Ok(())
}

// Pumps behind the camera can supply candidates. Filter by tank ID before checking layout.
pub(super) fn background(drawing: &Value, meter: &Value, tank: u64, pump: u64) -> Result<()> {
    meter_rows(meter, tank)?;
    ensure!(pump > 0 && tank != pump && drawing["devices"] == 2);
    let rows = drawing["rows"]
        .as_array()
        .context("background meter candidates")?;
    ensure!(rows.len() <= 8 && rows.iter().all(|r| r[0] == tank || r[0] == pump));
    let tank_rows: Vec<_> = rows.iter().filter(|r| r[0] == tank).collect();
    ensure!(
        json!(tank_rows) == meter["rows"],
        "background meter rows differ from close-up"
    );
    ensure!(
        drawing["meter"] == meter["meter"],
        "background meter shifted"
    );
    ensure!(drawing["labels"] == 5 && drawing["glyphs"] == meter["glyphs"]);
    ensure!(
        number(drawing, "solid_parts")? > 0 && drawing["calls"][0].as_u64().is_some_and(|n| n > 0)
    );
    let [x, y, u, v] = rect(&drawing["bounds"])?;
    ensure!(x > 660. && u - x >= 60. && v - y >= 24.);
    Ok(())
}

pub(super) fn projection(bounds: &Value) -> Result<()> {
    let [x, y, u, v] = rect(bounds)?;
    ensure!(x > 660. && y >= 160. && v <= 380. && u - x >= 60. && v - y >= 24.);
    Ok(())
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

pub(super) fn meter(bytes: &[u8], bounds: &Value) -> Result<Value> {
    let [x, y, u, v] = rect(bounds)?;
    ensure!(u - x >= 60. && v - y >= 24.);
    let mut light = 0;
    let mut gold = 0;
    let mut dark = 0;
    let mut strokes = 0;
    // Split the tag, quantity, volume, pressure and range bands around both scale tracks.
    let bands = [(0, 15), (17, 32), (34, 48), (70, 86), (89, 100)];
    let mut ink = [0usize; 5];
    let mut lines = [0usize; 5];
    let mut vertical = vec![0usize; (u.ceil() - x.floor()) as usize];
    let height = (v.ceil() - y.floor()) as usize;
    let mut red = 0;
    for (row, line) in region(bytes, bounds)?.enumerate() {
        let band = bands
            .iter()
            .position(|&(a, b)| (a * height..b * height).contains(&(row * 100)));
        let mut last = false;
        let mut edges = 0;
        let mut hits = 0;
        for (column, &[r, g, b, _]) in line.iter().enumerate() {
            let white = r > 145 && g > 145 && b > 145 && r.abs_diff(b) < 35;
            let brass = r > 145 && r > g && g > b.saturating_add(25);
            light += usize::from(white);
            gold += usize::from(brass);
            dark += usize::from(r < 70 && g < 85 && b < 90);
            red += usize::from(r > 100 && r > g.saturating_add(45) && g < b.saturating_add(25));
            if r.max(g).max(b) > 130 {
                vertical[column] += 1;
            } else {
                vertical[column] = 0;
            }
            ensure!(
                vertical[column] * 4 < height,
                "bright vertical line through tank meter"
            );
            if let Some(index) = band {
                hits += usize::from(if index == 0 || index == 4 {
                    brass
                } else {
                    white
                });
            }
            edges += usize::from(!last && (white || brass));
            last = white || brass;
        }
        strokes += usize::from(edges >= 4);
        if let Some(index) = band {
            ink[index] += hits;
            lines[index] += usize::from(hits >= 3 && edges >= 3);
        }
    }
    let area = height * vertical.len();
    ensure!(
        dark * 2 > area && red * 50 < area,
        "obscured meter background"
    );
    ensure!(
        ink.iter().all(|&n| n >= 10) && lines.iter().all(|&n| n >= 2),
        "missing meter row"
    );
    ensure!(
        light >= 24 && gold >= 10 && dark >= 100 && strokes >= 4,
        "missing visible meter strokes or background"
    );
    Ok(json!({"white":light,"gold":gold,"dark":dark,"stroke_lines":strokes,"rows":ink}))
}

pub(super) fn preview(bytes: &[u8], blocked: bool) -> Result<Value> {
    let mut red = 0;
    let mut green = 0;
    let mut colors = [false; 256];
    for row in region(bytes, &json!([80, 110, 1200, 660]))? {
        for &[r, g, b, _] in row {
            colors[usize::from(if blocked { r } else { g })] = true;
            red += usize::from(r > 100 && r > g.saturating_add(45) && r > b.saturating_add(45));
            green += usize::from(g > 95 && g > r.saturating_add(40) && g > b.saturating_add(15));
        }
    }
    let (body, other) = if blocked { (red, green) } else { (green, red) };
    ensure!(
        colors.into_iter().filter(|&seen| seen).count() >= 32,
        "flat preview lighting"
    );
    ensure!(
        body > 1500 && body > other,
        "preview colour inconsistent with placement status"
    );
    Ok(json!({"red":red,"green":green}))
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
const MUTED: [u8; 3] = [173, 188, 187];

fn color(bytes: &[u8], bounds: &Value, rgb: [u8; 3]) -> Result<usize> {
    Ok(region(bytes, bounds)?
        .flatten()
        .filter(|p| (0..3).all(|k| p[k].abs_diff(rgb[k]) <= 2))
        .count())
}

// The 460-wide card has 12 units of padding per side. Sample button fills above and below each text segment.
fn button(bytes: &[u8], label: &Value, left: f64, scale: f64, rgb: [u8; 3]) -> Result<f64> {
    let [x, y, u, v] = rect(label)?;
    ensure!(((x - left) / scale - 8.).abs() <= 1. && u < 640.);
    ensure!((18.0..=22.).contains(&((v - y) / scale)));
    let middle = (y + v) / 2.;
    let span = (1280. - 2. * left) / 8.;
    for i in 0..8 {
        let start = left + i as f64 * span + 6. * scale;
        let end = start + span - 12. * scale;
        for dy in [-13., 13.] {
            let top = middle + (dy - 1.) * scale;
            let bottom = middle + (dy + 1.) * scale;
            let strip = json!([start, top, end, bottom]);
            let area = (end.ceil() - start.floor()) * (bottom.ceil() - top.floor());
            ensure!(
                color(bytes, &strip, rgb)? as f64 >= area * 0.85,
                "discontinuous button fill"
            );
        }
    }
    Ok(middle)
}

pub(super) fn tower(bytes: &[u8], boxes: &Value, scale: f64) -> Result<()> {
    let [l, t, r, b] = rect(&boxes["tower"])?;
    let [title, _, _, bottom] = rect(&boxes["建造规格"])?;
    ensure!((l + 218. * scale - 640.).abs() <= 2. && (title - l).abs() <= 1.);
    ensure!(bottom < t && r < 640. && (38.0..=42.).contains(&((b - t) / scale)));
    let mid = (t + b) / 2.;
    for (top, end) in [(t, mid), (mid, b)] {
        ensure!(color(bytes, &json!([l, top, r, end]), ACCENT)? > 30);
        let step = (r - l) / 3.;
        for j in 0..3 {
            let start = l + step * j as f64;
            let inner = json!([start, top + 3. * scale, start + step, end - 3. * scale]);
            ensure!(
                color(bytes, &inner, ACCENT)? >= 8,
                "incomplete column parameters"
            );
        }
    }
    // A single line can cross the midpoint. Require a clear gap between the two gold lines.
    let gap = json!([l, mid - 3. * scale, r, mid + 3. * scale]);
    let mut blank = 0;
    for line in region(bytes, &gap)? {
        if line
            .iter()
            .any(|p| (0..3).all(|k| p[k].abs_diff(ACCENT[k]) <= 2))
        {
            blank = 0;
        } else {
            blank += 1;
            if blank >= 2 {
                break;
            }
        }
    }
    ensure!(blank >= 2, "no gap between column parameter rows");
    let import = button(bytes, &boxes["导入塔体设计"], l, scale, [50; 3])?;
    let apply = button(bytes, &boxes["应用并预览"], l, scale, ACCENT)?;
    ensure!(import > b + 18. * scale && (68.0..=76.).contains(&((apply - import) / scale)));
    Ok(())
}

fn panel(bytes: &[u8], name: &str, shot: &Value, scale: f64) -> Result<()> {
    let boxes = &shot["boxes"];
    let title = match name {
        "inspect.png" | "control.png" => "设备检查",
        "spec.png" | "applied.png" => "建造规格",
        "report.png" => "二元蒸馏设计器",
        _ => return Ok(()),
    };
    let [x, y, u, v] = rect(&boxes[title])?;
    let base = color(bytes, &boxes[title], [20, 28, 29])?;
    ensure!(base as f64 > (u - x) * (v - y) * 0.25);
    ensure!(color(bytes, &boxes[title], [241, 240, 233])? > 50);
    match name {
        "inspect.png" | "control.png" => {
            // The 136-wide diagram contains a 78 by 110 tank outline or a central gold pump arrow.
            let pump = name == "control.png";
            let [_, top, _, _] = rect(&boxes[if pump { "pressure" } else { "liquid" }])?;
            let cx = x + 68. * scale;
            let cy = top + if pump { 37. } else { 68. } * scale;
            let patch = |dx: f64, dy: f64, w: f64, h: f64| {
                json!([
                    cx + (dx - w) * scale,
                    cy + (dy - h) * scale,
                    cx + (dx + w) * scale,
                    cy + (dy + h) * scale
                ])
            };
            if pump {
                ensure!(color(bytes, &boxes["confirmed"], GOOD)? > 30);
                ensure!(color(bytes, &patch(0., 0., 20., 6.), ACCENT)? > 20);
                for sign in [-1., 1.] {
                    ensure!(color(bytes, &patch(0., sign * 29., 10., 5.), MUTED)? > 8);
                }
            } else {
                for sign in [-1., 1.] {
                    ensure!(color(bytes, &patch(sign * 38., 0., 3., 45.), MUTED)? > 30);
                }
                ensure!(color(bytes, &patch(-27., 0., 7., 44.), [70, 86, 84])? > 40);
            }
        }
        "applied.png" => tower(bytes, boxes, scale)?,
        "spec.png" => ensure!(color(bytes, &boxes["capacity"], ACCENT)? > 30),
        _ => ensure!(color(bytes, &boxes["matched"], GOOD)? > 30),
    }
    Ok(())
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

pub(super) fn check(bytes: &[u8], name: &str, shot: &Value) -> Result<Value> {
    let scale = shot["ppp"].as_f64().context("image scale")?;
    ensure!((0.8..=1.5).contains(&scale));
    panel(bytes, name, shot, scale)?;
    let mut sight = [0usize; 2];
    for line in region(bytes, &json!([623, 383, 657, 417]))? {
        for p in line {
            for (index, color) in [[250, 153, 132], [226, 183, 114]].iter().enumerate() {
                sight[index] += usize::from((0..3).all(|j| p[j].abs_diff(color[j]) <= 2));
            }
        }
    }
    let labels: &[&str] = match name {
        "hud.png" | "reopen.png" => &["hp", "free"],
        "spec.png" => &[
            "建造规格",
            "capacity",
            "直径+",
            "高度+",
            "3",
            "4",
            "应用并预览",
        ],
        "blocked.png" | "valid.png" => &["hp"],
        "meter.png" => &["hp", "inspect"],
        "inspect.png" => &["设备检查", "liquid", "pressure"],
        "control.png" => &["设备检查", "confirmed", "停止泵"],
        "report.png" => &["二元蒸馏设计器", "matched", "保存设计"],
        "applied.png" => &["建造规格", "tower", "导入塔体设计", "应用并预览"],
        "pause.png" => &["游戏菜单", "设置", "返回主菜单"],
        "settings.png" => &["设置"],
        _ => anyhow::bail!("unknown screenshot"),
    };
    let mut result = json!({"sight":sight});
    for &name in labels {
        let count = text(bytes, &shot["boxes"][name]).with_context(|| format!("text {name}"))?;
        result["ink"][name] = json!(count);
    }
    match name {
        "hud.png" | "reopen.png" => {
            ensure!(
                sight.iter().sum::<usize>() < 5,
                "crosshair visible without capture"
            );
            result["toolbar"] = toolbar(bytes, shot)?;
        }
        "blocked.png" | "valid.png" => {
            let blocked = name == "blocked.png";
            toolbar(bytes, shot)?;
            ensure!(
                sight[usize::from(!blocked)] >= 5,
                "incorrect preview crosshair colour"
            );
            result["preview"] = preview(bytes, blocked)?;
        }
        "meter.png" | "pause.png" | "settings.png" => {
            ensure!((sight.iter().sum::<usize>() >= 5) == (name == "meter.png"));
            if name == "meter.png" {
                projection(&shot["drawing"]["bounds"])?;
                ensure!(rect(&shot["boxes"]["inspect"])?[1] > 400.);
            } else {
                let y = 800. - 68. * scale;
                ensure!(color(bytes, &json!([320, y - 2., 960, y + 3.]), ACCENT)? < 30);
                if name == "settings.png" {
                    // The settings sidebar contains multiple right-aligned gold values.
                    let mut runs = 0;
                    let mut previous = false;
                    for row in region(bytes, &json!([420, 160, 625, 590]))? {
                        let ink = row
                            .iter()
                            .filter(|p| {
                                p[0] > 140
                                    && p[0] > p[1].saturating_add(20)
                                    && p[1] > p[2].saturating_add(30)
                            })
                            .count()
                            >= 5;
                        runs += usize::from(ink && !previous);
                        previous = ink;
                    }
                    ensure!(runs >= 4, "missing settings option");
                }
                let upper = region(bytes, &json!([96, 56, 375, 142]))?
                    .flatten()
                    .filter(|p| p[0] > 135 && p[1] > 135 && p[2] > 115)
                    .count();
                ensure!(
                    (upper >= 80) == (name == "settings.png"),
                    "incorrect settings title region"
                );
                result["upper"] = json!(upper);
            }
            result["meter"] = meter(bytes, &shot["drawing"]["bounds"])?;
        }
        _ => {}
    }
    Ok(result)
}
