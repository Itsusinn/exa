//! Prescribe stage, device and text independently of the reported image name.
use super::{authority::Sample, ledger::Book, *};

pub(super) fn confirmation(frame: &Value, sample: &Sample) -> Result<String> {
    let u = &frame["utility"];
    let l = &frame["layout"];
    center(l, "取消")?;
    center(l, "summary")?;
    let expected = match frame["stage"].as_str() {
        Some("Discard" | "Review") => {
            ensure!(u["inspection"] == 1 && u["exact"].is_null());
            center(l, "确认弃置")?;
            format!(
                "确认丢弃发电机 #1 全部 {} mJ 燃料？不返还物品。",
                sample.balance.fuel
            )
        }
        Some("Drain" | "DrainFirst" | "Confirm") => {
            ensure!(u["inspection"] == 4 && sample.balance.step()? == 7);
            center(l, "确认排空")?;
            center(l, "exact")?;
            ensure!(
                u["exact"]
                    == format!(
                        "精确损耗　{} mol 原水，内能 {} J。",
                        sample.balance.moles, sample.balance.energy
                    ),
                "Drain amounts do not match the sample"
            );
            "排空常压罐 #4 将损失全部原水（约 0.25 L），不会获得饮用水。\n物质的量约 13.877 mol，内能约 20900 J。".to_owned()
        }
        _ => anyhow::bail!("unexpected loss confirmation"),
    };
    ensure!(u["confirmation"] == expected);
    Ok(expected)
}

pub(super) fn center(layout: &Value, name: &str) -> Result<[f64; 2]> {
    let [x, y, u, v] = serde_json::from_value::<[f64; 4]>(layout["boxes"][name].clone())?;
    ensure!(
        0. <= x && x < u && u <= 1280. && 0. <= y && y < v && v <= 800.,
        "text outside bounds"
    );
    Ok([(x + u) * 0.5, (y + v) * 0.5])
}

pub(super) fn layout(layout: &Value, panel: &str) -> Result<()> {
    ensure!(layout.as_object().is_some_and(|m| m.len() == 4));
    ensure!(layout["panel"] == panel && layout["editing"] == false);
    ensure!(layout["consumes"].is_boolean());
    if panel != "None" {
        ensure!(layout["consumes"] == true);
    }
    let boxes = layout["boxes"]
        .as_object()
        .context("missing visible text bounds")?;
    for name in boxes.keys() {
        center(layout, name)?;
    }
    Ok(())
}

pub(super) fn submission(stage: &str, label: &str) -> Option<(usize, u64)> {
    Some(match (stage, label) {
        ("Loaded", "装入第 12 格 × 1") => (1, 1),
        ("Shortage", "启动") => (2, 3),
        ("Power", "启动") => (3, 1),
        ("Claimed", "整批领取 3 份饮用水") => (4, 3),
        ("PurifierOff", "停机") => (5, 3),
        ("GeneratorOff", "停机") => (6, 1),
        ("Discarded", "确认弃置") => (7, 1),
        ("Drained", "确认排空") => (8, 4),
        _ => return None,
    })
}

struct Shot {
    stage: &'static str,
    device: u64,
    settled: usize,
    labels: &'static [&'static str],
}

const fn shot(
    stage: &'static str,
    device: u64,
    settled: usize,
    labels: &'static [&'static str],
) -> Shot {
    Shot {
        stage,
        device,
        settled,
        labels,
    }
}

const ROUTE: [Shot; 12] = [
    shot("Enter", 0, 0, &["hp", "free"]),
    shot("Fuel", 1, 0, &["已选12", "装入第 12 格 × 1"]),
    shot("Loaded", 1, 1, &["燃料余量　960 kJ", "上次本人请求 #1"]),
    shot(
        "Shortage",
        3,
        2,
        &["shortage", "饮用水　可取 0 份", "上次本人请求 #2"],
    ),
    shot("Rejected", 3, 2, &["rejected", "饮用水　可取 0 份"]),
    shot(
        "Produced",
        3,
        3,
        &["饮用水　可取 6 份", "整批领取 1 份饮用水"],
    ),
    shot("Claimed", 3, 4, &["饮用水　可取 3 份", "上次本人请求 #4"]),
    shot("Discard", 1, 6, &["summary", "确认弃置", "取消"]),
    shot("Drain", 4, 7, &["summary", "exact", "确认排空", "取消"]),
    shot("Details", 4, 7, &["moles", "energy"]),
    shot("Reopen", 1, 8, &["燃料余量　0 J"]),
    shot("Reserve", 3, 8, &["饮用水　可取 3 份"]),
];

pub(super) fn labels(name: &str) -> Result<&'static [&'static str]> {
    Ok(ROUTE[SHOTS
        .iter()
        .position(|n| *n == name)
        .context("unknown readback")?]
    .labels)
}

// Read the quantity only from a fully visible claim button. Scrolling can hide a previous value.
pub(super) fn claim_amount(frame: &Value, expected: u64) -> Result<()> {
    let layout = &frame["layout"];
    let amount = frame["utility"]
        .get("amount")
        .context("missing claim quantity")?;
    let mut buttons = layout["boxes"]
        .as_object()
        .context("missing text bounds")?
        .keys()
        .filter(|label| label.starts_with("整批领取"));
    if let Some(label) = buttons.next() {
        ensure!(buttons.next().is_none() && amount.as_u64() == Some(expected));
        ensure!(
            label == &format!("整批领取 {expected} 份饮用水"),
            "Claim label does not match {expected} portions"
        );
        center(layout, label)?;
    } else {
        ensure!(frame["stage"] == "MaxPage" && amount.is_null());
    }
    Ok(())
}

pub(super) fn quantity(frame: &Value, expected: u64) -> Result<()> {
    ensure!(
        !frame["authority"]["devices"][2]["reading"]["status"]
            .as_str()
            .is_some_and(|s| s.contains("供电不足")),
        "Unexpected power shortage"
    );
    let u = &frame["utility"];
    ensure!(u["inspection"] == 3 && u["target"] == 3 && u["confirmation"].is_null());
    ensure!(frame["capture"] == "Free" && frame["focused"] == true);
    let l = &frame["layout"];
    ensure!(l["panel"] == "Inspection" && l["editing"] == false && l["consumes"] == true);
    center(l, "+1")?;
    center(l, "饮用水　可取 6 份")?;
    claim_amount(frame, expected)
}

pub(super) fn shortage(frame: &Value) -> Result<()> {
    ensure!(
        frame["authority"]["devices"][2]["reading"]["status"]
            .as_str()
            .is_some_and(|status| status.contains("供电不足")),
        "Expected a power shortage"
    );
    ensure!(frame["utility"]["inspection"] == 3 && frame["utility"]["target"] == 3);
    Ok(())
}

pub(super) fn checkpoint(index: usize, frame: &Value, sample: &Sample, book: &Book) -> Result<()> {
    let s = ROUTE.get(index).context("unexpected image")?;
    ensure!(frame["stage"] == s.stage && frame::ready(frame));
    let drawing = &frame["utility"]["drawing"];
    ensure!(drawing["devices"] == 4 && number(drawing, "solid_parts")? > 0);
    ensure!(drawing["preview_parts"] == 0 && drawing["calls"][0].as_u64().is_some_and(|n| n > 0));
    book.settled(s.settled)?;
    ensure!(sample.balance.step()? == s.settled && sample.ack > 0);
    let l = &frame["layout"];
    if s.device == 0 {
        layout(l, "None")?;
        ensure!(l["consumes"] == false);
    } else {
        layout(l, "Inspection")?;
        center(l, "设备检查")?;
        ensure!(frame["utility"]["inspection"] == s.device);
    }
    for label in s.labels {
        center(l, label)?;
    }
    if matches!(s.stage, "Shortage" | "Rejected") {
        shortage(frame)?;
    }
    if s.stage == "Produced" {
        ensure!(sample.balance.reserve == 6 && frame["utility"]["amount"] == 1);
    }
    if s.stage == "Fuel" {
        ensure!(frame["utility"]["selected"] == 12);
    }
    if matches!(s.stage, "Drain" | "Discard" | "Details") {
        ensure!(frame["utility"]["confirmation"].is_string());
        if frame["readback"] == true || s.stage == "Details" {
            ensure!(frame["utility"]["ticket_same"] == true);
        }
    }
    if matches!(s.stage, "Reopen" | "Reserve") {
        book.reopened(&sample.facts, &frame["authority"])?;
        ensure!(
            !l["boxes"]
                .as_object()
                .unwrap()
                .keys()
                .any(|k| k.starts_with("上次本人请求 #")),
            "Receipt visible before the first request"
        );
    }
    Ok(())
}
