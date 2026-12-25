//! Keep image evidence separate from the digest that binds a particular frame.
use super::*;

fn inspected(i: usize) -> Option<u64> {
    match i {
        0 | 3 | 11 | 19 => Some(15),
        1 => Some(6),
        2 | 13 | 14 => Some(8),
        4 => Some(3),
        5 | 8 => Some(2),
        _ => None,
    }
}

pub(super) fn scene(f: &Value, i: usize) -> Result<()> {
    let a = &f["authority"];
    ledger::devices(a)?;
    ensure!(f["ready"] == true);
    if let Some(id) = inspected(i) {
        ensure!(
            a["inspection"][0] == id
                && f["layout"]["panel"] == "Inspection"
                && f["capture"] == "Free"
        );
    } else {
        ensure!(
            a["inspection"].is_null()
                && f["layout"]["panel"] == "None"
                && f["capture"] == "Captured"
        );
    }
    let fuel = &a["balance"][3];
    let d = &a["devices"];
    match i {
        0 => ensure!(fuel == 1_200_000_000 && d["15"][1] == true),
        1 => ensure!(
            ledger::status(a, "6", "供电不足"),
            "Unexpected intake status"
        ),
        2 => ensure!(
            ledger::status(a, "8", "原水不足"),
            "Unexpected purifier status"
        ),
        3 => ensure!(
            ledger::status(a, "6", "取水中") && d["15"][1] == true,
            "Unexpected generator status"
        ),
        4 => ensure!(d["3"][2] == 0 && a["balance"][1] == 0),
        5 => ensure!(ledger::pumping(a)),
        6 | 10 => ensure!(ledger::pumping(a) && a["target"] == if i == 6 { 12 } else { 16 }),
        7 | 8 => ensure!(ledger::off(a) && a["inventory"] == 3),
        9 => input::preview(f)?,
        11 | 19 => ensure!(ledger::off(a) && d["15"][1] == false),
        12 => ensure!(a["protected"] == true),
        13 => ensure!(a["inventory"] == 4),
        14 => ensure!(a["inventory"] == 5 && a["status"] == json!([8, 9, true])),
        15 | 17 | 18 => {
            let id = if i == 15 { 1 } else { i - 15 };
            let prefix = [
                "已使用 饮用水",
                "已从水面饮水",
                "已领取口粮和饮用水各一份、绷带两件",
            ][id - 1];
            ensure!(
                a["needs"][0] == id
                    && a["feedback"]
                        .as_str()
                        .is_some_and(|s| s.starts_with(prefix)),
                "Needs update mismatch"
            );
        }
        16 => ensure!(a["pond"] == true),
        _ => anyhow::bail!("Unexpected readback"),
    }
    Ok(())
}

pub(super) fn shot(f: &Value, i: usize) -> Result<Value> {
    let d = &f["drawing"];
    let rows = d["rows"].as_array().context("Missing instrument rows")?;
    ensure!(!rows.is_empty() && rows.len() <= 90);
    let labels = &f["visible"];
    if inspected(i).is_some() {
        ensure!(
            input::visible(labels, "设备检查")?,
            "Missing inspection title"
        );
    }
    let required = match i {
        0 => Some("上次本人请求 #3 已完成"),
        3 => Some("上次本人请求 #7 已完成"),
        6 => Some("E 查看电缆 #12"),
        7 | 12 => Some("E 查看燃料发电机 #15"),
        10 => Some("E 查看电缆 #16"),
        11 => Some("上次本人请求 #8 已完成"),
        15 => Some("已使用 饮用水"),
        16 | 17 => Some("H 饮水"),
        18 => Some("已领取口粮"),
        1 | 8 => Some("供电不足"),
        2 => Some("原水不足"),
        9 => Some("相邻电缆 2 段"),
        13 => Some("整批领取 11 份"),
        14 => Some("上次本人请求 #9 已完成"),
        _ => None,
    };
    if let Some(s) = required {
        ensure!(input::visible(labels, s)?, "Missing checkpoint text");
    }
    if i == 14 {
        ensure!(
            input::visible(labels, "仍有物料，不能拆除")?,
            "Missing protection message"
        );
    }
    let mut rects = vec![];
    for label in labels.as_array().context("Missing visible rows")? {
        let [x, y, r, b] = bounds::label(label)?;
        if r - x >= 46. && b - y >= 14. {
            rects.push(label["rect"].clone());
        }
    }
    ensure!(!rects.is_empty());
    let a = &f["authority"];
    Ok(
        json!({"index":i,"present":f["present"],"rgba_sha256":f["rgba_sha256"],"rects":rects,
"ppp":f["ppp"],"authority":{"slot":a["slot"]},"tick":a["tick"],"ack":a["ack"],"devices":d["devices"],
"labels":d["labels"],"glyphs":d["glyphs"],"balance":a["balance"]}),
    )
}

pub(super) fn pixels(bytes: &[u8], shot: &Value) -> Result<Value> {
    let i = usize::try_from(number(shot, "index")?)?;
    let bar = if inspected(i).is_none() {
        bounds::toolbar(bytes, shot)?
    } else {
        Value::Null
    };
    let rects = shot["rects"].as_array().context("Missing text bounds")?;
    if inspected(i).is_some() {
        panel(bytes, i, rects)?;
    } else {
        world(bytes, i)?;
    }
    let mut ink = 0;
    for rect in rects {
        ink += bounds::text(bytes, rect)?;
    }
    Ok(json!({"toolbar":bar,"ink":ink}))
}
type Color = fn([u8; 4]) -> bool;
fn gold([r, g, b, _]: [u8; 4]) -> bool {
    r >= 196 && (149..=191).contains(&g) && b <= 124 && r > g + 24
}
fn white([r, g, b, _]: [u8; 4]) -> bool {
    r >= 198 && g >= 194 && b >= 182 && r.abs_diff(g) < 16
}

fn samples(bytes: &[u8], area: [usize; 4], color: Color) -> Result<usize> {
    Ok(bounds::region(bytes, &json!(area))?
        .map(|row| row.iter().filter(|&&p| color(p)).count())
        .sum())
}

fn span(bytes: &[u8], [x, y, r, b]: [usize; 4], color: Color) -> Result<(usize, usize)> {
    let mut left = r;
    let mut right = x;
    for row in bounds::region(bytes, &json!([x, y, r, b]))? {
        if let Some(i) = row.iter().position(|&p| color(p)) {
            left = left.min(x + i);
        }
        if let Some(i) = row.iter().rposition(|&p| color(p)) {
            right = right.max(x + i);
        }
    }
    ensure!(right > left, "Expected readable strokes");
    Ok((left, right))
}

fn panel(bytes: &[u8], i: usize, rects: &[Value]) -> Result<()> {
    let right = |top: f64| -> Result<f64> {
        rects
            .iter()
            .find(|r| r[1].as_f64().is_some_and(|v| (v - top).abs() < 0.6))
            .and_then(|r| r[2].as_f64())
            .context("Missing reference row")
    };
    let (left, end) = span(bytes, [215, 116, 800, 145], gold)?;
    ensure!(
        left.abs_diff(221) < 4 && (right(115.)? - end as f64).abs() < 6.,
        "Wrong title width"
    );
    if i == 13 {
        ensure!(samples(bytes, [650, 194, 920, 215], white)? > 320);
    } else {
        let (left, end) = span(bytes, [397, 191, 800, 218], white)?;
        ensure!(
            left.abs_diff(401) < 4 && (right(190.)? - end as f64).abs() < 7.,
            "Wrong readout width"
        );
    }
    if matches!(i, 0 | 3) {
        // Receipt 3 has a lower-right arc; receipt 7 has a diagonal downstroke.
        let arc = samples(bytes, [367, 383, 371, 388], white)?;
        let stroke = samples(bytes, [363, 384, 367, 388], white)?;
        ensure!(
            if i == 0 {
                arc >= 5 && stroke < 3
            } else {
                arc < 3 && stroke >= 5
            },
            "Wrong generator receipt"
        );
    }
    if matches!(i, 11 | 19) {
        let receipt = samples(bytes, [345, 370, 565, 395], white)?;
        ensure!(if i == 11 { receipt > 170 } else { receipt == 0 });
    }
    Ok(())
}

fn world(bytes: &[u8], i: usize) -> Result<()> {
    let (left, right) = span(bytes, [430, 425, 850, 451], gold)?;
    let width = right - left;
    match i {
        6 | 10 => {
            ensure!((129..=141).contains(&width));
            // Cable 12 has a diagonal; cable 16 has an enclosed lower bowl.
            let bowl = samples(bytes, [705, 439, 709, 444], gold)?;
            let diagonal = samples(bytes, [705, 433, 709, 437], gold)?;
            ensure!(
                if i == 6 {
                    bowl < 3 && diagonal >= 4
                } else {
                    bowl >= 5 && diagonal < 3
                },
                "Wrong cable number"
            );
        }
        7 | 12 => {
            ensure!((190..=202).contains(&width));
            let arrow = samples(bytes, [10, 550, 390, 711], |[r, g, b, _]| {
                r > 228 && g > 225 && b < 120
            })?;
            ensure!(
                if i == 7 { arrow > 240 } else { arrow < 20 },
                "Unexpected pump orientation"
            );
        }
        9 => ensure!((124..=145).contains(&width)),
        15..=18 => {
            let message = samples(bytes, [425, 349, 855, 373], white)?;
            if i == 16 {
                ensure!(message == 0);
            } else {
                let (start, end) = span(bytes, [425, 349, 855, 373], white)?;
                ensure!(
                    message > 130
                        && match i {
                            15 => start.abs_diff(577) < 4,
                            17 => start.abs_diff(570) < 4,
                            18 => end - start > 315,
                            _ => false,
                        }
                );
            }
            ensure!((width > 260) == matches!(i, 16 | 17));
        }
        _ => anyhow::bail!("Unexpected HUD view"),
    }
    Ok(())
}

#[test]
fn blank_or_truncated_regions_cannot_supply_glyphs() {
    let blank = vec![0; 1280 * 800 * 4];
    assert!(span(&blank, [430, 425, 850, 451], gold).is_err());
    assert!(samples(&blank[..120], [215, 116, 800, 145], white).is_err());
}
