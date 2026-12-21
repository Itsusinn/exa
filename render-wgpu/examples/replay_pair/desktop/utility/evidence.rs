//! 只从运行目录读取固定名称，不让事件内容指定路径。逐图解码，不缓存整组像素。
use super::*;
use fixture::read;
use std::collections::BTreeSet;

pub(super) fn bind(rgba: &[u8], shot: &Value) -> Result<String> {
    ensure!(rgba.len() == 1280 * 800 * 4);
    let digest = sha256(rgba);
    ensure!(shot["rgba_sha256"] == digest, "实际回读和同帧像素摘要不符");
    Ok(digest)
}

pub(super) fn timeline(
    dir: &Path,
    report: &mut Value,
    review: impl FnOnce(&[u8], &Value, &Value) -> Result<Value>,
) -> Result<Value> {
    let out = dir.join("out");
    let events = read(&out.join("events.jsonl"), 64 << 20)?;
    let raw = read(&out.join("result.json"), 8192)?;
    let result = records::parse(std::str::from_utf8(&raw)?)?;
    let stdout = read(&dir.join("stdout.log"), 16 << 20)?;
    report["sha256"] = json!({"events.jsonl":sha256(&events),"result.json":sha256(&raw),
        "stdout.log":sha256(&stdout)});
    let summary = review(&events, &result, report)?;
    ensure!(summary["stops"][1]["manifest_bytes"] == result["manifest_bytes"]);
    Ok(summary)
}

// 用同一个独立像素判据复核原图和错位图。错位反例必须通过解码才进入判定。
pub(super) fn images(
    dir: &Path,
    report: &mut Value,
    summary: &mut Value,
    check: impl Fn(&[u8], &str, &Value) -> Result<Value>,
) -> Result<()> {
    let mut hashes = BTreeSet::new();
    let mut last = 0;
    for name in SHOTS {
        let shot = &summary["shots"][name];
        let frame = number(shot, "present")?;
        ensure!(frame > last && frame <= number(summary, "presented")?);
        last = frame;
        let png = read(&dir.join("out").join(name), 8 << 20)?;
        let rgba = audit::pixels(&png, SIZE)?;
        ensure!(hashes.insert(bind(&rgba, shot)?), "重复画面");
        report["sha256"][name] = json!(sha256(&png));
        let result =
            check(&rgba, name, shot).with_context(|| format!("生存供水供电画面 {name}"))?;
        #[cfg(test)]
        for other in SHOTS {
            if other != name {
                ensure!(
                    check(&rgba, other, &summary["shots"][other]).is_err(),
                    "{name} 被误判为 {other}"
                );
            }
        }
        summary["pixels"][name] = result;
    }
    Ok(())
}
