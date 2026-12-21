//! Reject every off-diagonal pair by pixels and independently by frame digest.
use super::*;
use std::collections::BTreeSet;

fn bind(rgba: &[u8], shot: &Value) -> Result<String> {
    ensure!(rgba.len() == 1280 * 800 * 4);
    let digest = sha256(rgba);
    ensure!(shot["rgba_sha256"] == digest, "frame RGBA digest mismatch");
    Ok(digest)
}

pub(super) fn verify(dir: &Path, origin: &checkpoint::Origin, report: &mut Value) -> Result<()> {
    let _run = pin(dir)?;
    let names = BTreeSet::from(["user", "out", "exit.txt", "stdout.log"].map(String::from));
    #[cfg(test)]
    let names = if dir.join("native-station.json").try_exists()? {
        let mut names = names;
        read(&dir.join("native-station.json"), 1 << 20)?;
        names.insert("native-station.json".into());
        names
    } else {
        names
    };
    exact(dir, names)?;
    ensure!(read(&dir.join("exit.txt"), 8)? == b"0\n");
    let out = dir.join("out");
    let _out = directory(&out)?;
    exact(
        &out,
        SHOTS
            .into_iter()
            .chain(["events.jsonl", "result.json"])
            .map(String::from)
            .collect(),
    )?;
    let events = read(&out.join("events.jsonl"), 128 << 20)?;
    let raw = read(&out.join("result.json"), 8192)?;
    let stdout = read(&dir.join("stdout.log"), 16 << 20)?;
    let result = records::parse(std::str::from_utf8(&raw)?)?;
    let mut summary = route::timeline(&events, &result, report)?;
    let hammer = summary["hammer_sha256"]
        .as_str()
        .context("missing hammer digest")?;
    let disk = origin.verify(dir, hammer)?;
    ensure!(disk["manifest_bytes"] == result["manifest_bytes"]);
    summary["disk"] = disk;
    report["sha256"] = json!({"events.jsonl":sha256(&events),"result.json":sha256(&raw),
        "stdout.log":sha256(&stdout)});
    let mut seen = BTreeSet::new();
    let mut ambiguous = Vec::new();
    for name in SHOTS {
        let png = read(&out.join(name), 8 << 20)?;
        let rgba = audit::pixels(&png, SIZE)?;
        let shot = &summary["shots"][name];
        let digest = bind(&rgba, shot)?;
        ensure!(seen.insert(digest.clone()), "duplicate readback");
        report["sha256"][name] = json!(sha256(&png));
        let metrics =
            visual::pixels(&rgba, shot).with_context(|| format!("station image {name}"))?;
        for other in SHOTS {
            if other != name {
                let target = &summary["shots"][other];
                ensure!(target["rgba_sha256"] != digest);
                if visual::pixels(&rgba, target).is_ok() {
                    ambiguous.push([name, other]);
                }
            }
        }
        summary["pixels"][name] = metrics;
    }
    summary["swaps"] = json!({"binding_rejected":210,"pixel_rejected":210-ambiguous.len(),
        "pixel_ambiguous":ambiguous});
    ensure!(
        ambiguous.is_empty(),
        "indistinguishable station views: {ambiguous:?}"
    );
    report["audit"] = summary;
    Ok(())
}
