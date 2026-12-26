//! Check the current theme and layout. Verify glyph meaning and Chinese legibility by visual review.
use super::*;

const INK: [u8; 3] = [20, 28, 29];
const SURFACE: [u8; 3] = [35, 46, 48];
const ACCENT: [u8; 3] = [226, 183, 114];

fn matches(p: &[u8; 4], color: [u8; 3]) -> bool {
    (0..3).all(|k| p[k].abs_diff(color[k]) <= 1)
}

fn bright(p: &[u8; 4]) -> bool {
    p[0] > 140 && p[1] > 140 && p[2] > 100
}

pub(super) fn check(bytes: &[u8], name: &str, shot: &Value) -> Result<Value> {
    let [w, h] = SIZE.map(|n| n as usize);
    ensure!(bytes.len() == w * h * 4);
    let rgba = bytes.as_chunks::<4>().0;
    let scale = shot["ppp"].as_f64().context("layout scale")?;
    ensure!((0.8..=1.5).contains(&scale));
    let px = |n: f64| (n * scale).round() as usize;
    let region = |x: usize, y: usize, dx: usize, dy: usize, predicate: fn(&[u8; 4]) -> bool| {
        rgba.chunks_exact(w)
            .take((y + dy).min(h))
            .skip(y.saturating_sub(dy))
            .flat_map(|row| &row[x.saturating_sub(dx)..(x + dx).min(w)])
            .filter(|p| predicate(p))
            .count()
    };
    let text = |tag: &str| -> Result<usize> {
        let [x, y] = serde_json::from_value::<[f64; 2]>(shot["labels"][tag].clone())?;
        ensure!((0.0..w as f64).contains(&x) && (0.0..h as f64).contains(&y));
        let count = region(x as usize, y as usize, px(32.), px(10.), bright);
        ensure!(count > 24, "missing strokes for {tag}");
        Ok(count)
    };
    let hp = text("hp")?;
    if matches!(name, "hud.png" | "reopen.png") {
        // Only the selected slot may have a brass border. Check the free-look hint and terrain contrast.
        let slot = number(shot, "slot")? as usize;
        ensure!(slot < 9 && (name == "reopen.png") == (slot == 8));
        let x = w / 2 - px(305.);
        let mut edges = [0; 9];
        for (i, edge) in edges.iter_mut().enumerate() {
            let mid = x + px((i as f64 + 0.5) * 610. / 9.);
            *edge = region(mid, h - px(68.), px(25.), px(4.), |p| matches(p, ACCENT));
            ensure!((*edge >= 30) == (i == slot), "incorrect hotbar selection");
        }
        let mut palette = std::collections::BTreeSet::new();
        for row in rgba.chunks_exact(w).skip(200).take(175).step_by(3) {
            palette.extend(row.iter().step_by(3).copied());
        }
        ensure!(palette.len() >= 32, "missing terrain detail");
        return Ok(json!({"hp":hp,"needs":text("needs")?,"free":text("free")?,
            "edges":edges,"colors":palette.len()}));
    }

    let mut grid = 0usize;
    let mut pairs = 0usize;
    let mut previous = false;
    let mut gold = 0;
    let mut surface = 0;
    for row in rgba.chunks_exact(w).skip(150).take(540) {
        let mut cells = 0;
        let mut wide = 0;
        let mut length = 0;
        for p in row {
            gold += usize::from(matches(p, ACCENT));
            if matches(p, SURFACE) || matches(p, [49, 65, 63]) {
                length += 1;
                surface += 1;
            } else if length > 0 {
                cells += usize::from((px(66.)..=px(77.)).contains(&length));
                wide += usize::from((w / 3..=w / 2).contains(&length));
                length = 0;
            }
        }
        grid += usize::from(cells >= 8);
        if wide == 2 && !previous {
            pairs += 1;
        }
        previous = wide == 2;
    }
    let title = match name {
        "inventory.png" => {
            ensure!(grid > 30, "missing inventory grid");
            text("身体  B")?;
            text("随身制作  C")?;
            text("行动记录与聊天")?;
            text("随身物品")?
        }
        "body.png" => {
            ensure!(
                pairs >= 3 && grid == 0,
                "missing three rows of paired body parts"
            );
            text("needs")?;
            text("返回背包  B")?;
            text("身体状况")?
        }
        "craft.png" => {
            ensure!(
                grid == 0 && gold > 3500 && surface > 180_000,
                "missing recipe selector and details"
            );
            text("返回背包")?;
            text("随身制作")?
        }
        "chat.png" => {
            let center = region(w / 2, 420, px(300.), px(120.), |p| matches(p, SURFACE));
            let editor = region(
                w / 2,
                shot["labels"]["发送"][1]
                    .as_f64()
                    .context("send position")? as usize,
                px(200.),
                px(10.),
                |p| matches(p, INK),
            );
            ensure!(center > px(300.) * px(120.) * 3 && editor > px(200.) * px(10.));
            ensure!(grid == 0 && gold < 3500);
            text("行动记录")?
        }
        _ => anyhow::bail!("unknown screenshot"),
    };
    Ok(
        json!({"hp":hp,"title":title,"grid_lines":grid,"paired_bands":pairs,
        "gold":gold,"surface":surface}),
    )
}
