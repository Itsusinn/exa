//! Stage a fresh, independently verified copy of a stopped native construction run.
use super::{
    audit, frame, input as motion,
    ledger::{ITEMS, PLAN},
    stream::Stream,
    visual as bounds, SIZE,
};
use super::{checkpoint, copy, create, directory, exact, lock, pin, read, records, sha256, Phase};
use records::number;
#[cfg(test)]
#[path = "operation/captured.rs"]
mod captured;
#[path = "operation/input.rs"]
mod input;
#[path = "operation/ledger.rs"]
mod ledger;
#[path = "operation/trace.rs"]
mod trace;
#[path = "operation/visual.rs"]
mod visual;
use anyhow::{ensure, Context, Result};
use checkpoint::{hammer_hash, hashes, snapshot_with_identity, Files};
use serde_json::{json, Value};
use std::{
    collections::BTreeSet,
    env,
    fs::File,
    path::{Path, PathBuf},
};
use trace::Review;

pub(in super::super) const PROFILE: &str = "exa-native-operation-v1";
pub(in super::super) const SHOTS: [&str; 20] = [
    "no-load.png",
    "without-power-6.png",
    "without-power-8.png",
    "powered.png",
    "closed-valve.png",
    "pumping.png",
    "wire-live.png",
    "wire-cut.png",
    "outage-pump.png",
    "wire-preview.png",
    "wire-restored.png",
    "generator-off.png",
    "protected.png",
    "batch.png",
    "collected.png",
    "drank.png",
    "pond.png",
    "direct-drink.png",
    "claim.png",
    "reopened-generator.png",
];

const LOCKS: [&str; 2] = ["client.uuid.lock", "world3d.bin.lock"];

pub(in super::super) struct Origin {
    dir: PathBuf,
    construction: Files,
    hammer: String,
    marker: String,
    digest: String,
    _held: Vec<File>,
}

fn decimal(s: &str) -> Result<i64> {
    let n = s.parse::<i64>()?;
    ensure!(n > 0 && n.to_string() == s);
    Ok(n)
}

fn target() -> PathBuf {
    Path::new(env!("CARGO_MANIFEST_DIR"))
        .parent()
        .unwrap()
        .parent()
        .unwrap()
        .join("target")
}

fn validate(report: &Value, dir: &Path, files: &Files) -> Result<String> {
    records::fields(
        report,
        &json!({"passed":true,"profile":super::PROFILE,"mode":"native-station",
        "host":"wgpu","adapter":super::ADAPTER,"run":dir.to_str().context("Invalid path")?,
        "exit":0,"window_exit":0,"timeout":false}),
    )?;
    ensure!(report["pid"].as_u64().is_some_and(|p| p > 0) && report["pid"] == report["window_pid"]);
    let audit = &report["audit"];
    ensure!(audit["stops"].as_array().is_some_and(|s| s.len() == 2));
    let shots = audit["shots"]
        .as_object()
        .context("Missing construction views")?;
    ensure!(shots.len() == 15 && super::SHOTS.iter().all(|k| shots.contains_key(*k)));
    ensure!(
        audit["swaps"] == json!({"pixel_rejected":210,"binding_rejected":210,"pixel_ambiguous":[]})
    );
    records::fields(
        &audit["disk"],
        &json!({"version":29,"regions":4,"locks_released":true,"identity_same":true,
        "sha256":hashes(files),"manifest_bytes":files[Path::new("world3d.bin")].len()}),
    )?;
    let hammer = hammer_hash(files)?;
    ensure!(audit["hammer_sha256"] == hammer);
    Ok(hammer)
}

impl Origin {
    fn open(n: i64, source: &str, expected: &str) -> Result<Self> {
        let id = decimal(source)?;
        ensure!(n != id && expected.len() == 64 && expected.bytes().all(|b| b.is_ascii_hexdigit()));
        let dir = target().join(format!("r10-native-{id:032x}"));
        let user = dir.join("user");
        let mut held = pin(&user)?;
        for key in LOCKS {
            held.push(lock(&user.join(key))?);
        }
        let construction = snapshot_with_identity(&user, Phase::Saved, "client.uuid", false)?;
        let raw = read(&dir.join("native-station.json"), 1 << 20)?;
        let digest = sha256(&raw);
        ensure!(
            digest.eq_ignore_ascii_case(expected),
            "Construction report changed"
        );
        let report = records::parse(std::str::from_utf8(&raw)?)?;
        let hammer = validate(&report, &dir, &construction)?;
        Ok(Self {
            dir,
            construction,
            hammer,
            marker: format!("{source}\n{digest}\n"),
            digest,
            _held: held,
        })
    }

    fn unchanged(&self) -> Result<()> {
        ensure!(sha256(&read(&self.dir.join("native-station.json"), 1 << 20)?) == self.digest);
        ensure!(
            snapshot_with_identity(&self.dir.join("user"), Phase::Saved, "client.uuid", false)?
                == self.construction
        );
        Ok(())
    }

    fn stopped(&self, root: &Path, identity: &str) -> Result<Files> {
        let _pins = pin(root)?;
        let _world = lock(&root.join("world3d.bin.lock"))?;
        let _client = lock(&root.join(format!("{identity}.lock")))?;
        let files = snapshot_with_identity(root, Phase::Saved, identity, true)?;
        let id = Path::new("client.uuid");
        let world = Path::new("world3d.bin");
        ensure!(files[id] == self.construction[id] && hammer_hash(&files)? == self.hammer);
        ensure!(checkpoint::saved(&files[world])? != checkpoint::saved(&self.construction[world])?);
        Ok(files)
    }
}

pub(in super::super) fn claim(id: &str, dir: &Path) -> Result<Origin> {
    let n = super::run(id)?;
    ensure!(dir == target().join(format!("r10-native-{id}")));
    let user = dir.join("user");
    let _pins = pin(&user)?;
    exact(dir, BTreeSet::from(["user".into()]))?;
    exact(&user, BTreeSet::new())?;
    let origin = Origin::open(
        n,
        &env::var("EXA_STATION_RUN")?,
        &env::var("EXA_STATION_REPORT_SHA256")?,
    )?;
    create(&dir.join("origin.txt"), origin.marker.as_bytes())?;
    copy(&user, &origin.construction)?;
    for name in LOCKS {
        create(&user.join(name), &[])?;
    }
    ensure!(
        snapshot_with_identity(&user, Phase::Saved, "client.uuid", false)? == origin.construction
    );
    origin.unchanged()?;
    Ok(origin)
}

/// Run a distribution capture on an isolated copy of a verified stopped operation.
pub(in super::super) fn packaged(
    user: &Path,
    capture: impl FnOnce() -> Result<()>,
) -> Result<Value> {
    let n = decimal(&env::var("EXA_UTILITY_RUN")?)?;
    let source = target().join(format!("r10-native-{n:032x}"));
    let src = source.join("user");
    let _source = pin(&src)?;
    let _dest = pin(user)?;
    let _identity = lock(&src.join(LOCKS[0]))?;
    let _world = lock(&src.join(LOCKS[1]))?;
    let report = source.join("native-operation.json");
    let digest = env::var("EXA_OPERATION_REPORT_SHA256")?;
    let raw = read(&report, 2 << 20)?;
    ensure!(
        digest.eq_ignore_ascii_case(&sha256(&raw)),
        "Operation report changed"
    );
    let evidence = records::parse(std::str::from_utf8(&raw)?)?;
    records::fields(
        &evidence,
        &json!({"passed":true,"profile":PROFILE,"mode":"native-operation",
        "host":"wgpu","adapter":super::ADAPTER,"run":source.to_str().context("Invalid source")?,
        "exit":0,"window_exit":0,"timeout":false}),
    )?;
    let snapshot = |p: &Path| snapshot_with_identity(p, Phase::Saved, "client.uuid", true);
    let before = snapshot(&src)?;
    ensure!(evidence["audit"]["disk"]["sha256"] == hashes(&before));
    let hammer = hammer_hash(&before)?;
    ensure!(evidence["audit"]["hammer_sha256"] == hammer);
    copy(user, &before)?;
    for name in LOCKS {
        create(&user.join(name), &[])?;
    }
    ensure!(snapshot(user)? == before);
    let status = capture();
    ensure!(
        snapshot(&src)? == before && read(&report, 2 << 20)? == raw,
        "Original changed"
    );
    let _dest_identity = lock(&user.join(LOCKS[0]))?;
    let _dest_world = lock(&user.join(LOCKS[1]))?;
    status?;
    let after = snapshot(user)?;
    let id = Path::new("client.uuid");
    let manifest = Path::new("world3d.bin");
    ensure!(after[id] == before[id] && hammer_hash(&after)? == hammer);
    ensure!(checkpoint::saved(&after[manifest])? != checkpoint::saved(&before[manifest])?);
    Ok(
        json!({"source":n, "source_sha256":digest,"before":hashes(&before),"after":hashes(&after),
        "identity_same":true,"hammer_sha256":hammer,"locks_released":true,"independent_decode":false}),
    )
}

fn bind(rgba: &[u8], shot: &Value) -> Result<String> {
    ensure!(rgba.len() == 1280 * 800 * 4);
    let digest = sha256(rgba);
    ensure!(shot["rgba_sha256"] == digest, "frame RGBA digest mismatch");
    Ok(digest)
}

pub(in super::super) fn verify(dir: &Path, origin: &Origin, report: &mut Value) -> Result<()> {
    let _run = pin(dir)?;
    let names =
        BTreeSet::from(["origin.txt", "user", "out", "exit.txt", "stdout.log"].map(String::from));
    #[cfg(test)]
    let names = if dir.join("native-operation.json").try_exists()? {
        let mut names = names;
        read(&dir.join("native-operation.json"), 1 << 20)?;
        names.insert("native-operation.json".into());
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
            .chain(["events.jsonl", "result.json", "timeline.jsonl"])
            .map(String::from)
            .collect(),
    )?;
    let events = read(&out.join("events.jsonl"), 128 << 20)?;
    let raw = read(&out.join("result.json"), 8192)?;
    let stdout = read(&dir.join("stdout.log"), 16 << 20)?;
    let result = records::parse(std::str::from_utf8(&raw)?)?;
    let marker = read(&dir.join("origin.txt"), 128)?;
    ensure!(marker == origin.marker.as_bytes());
    let timeline = read(&out.join("timeline.jsonl"), 2 << 20)?;
    let mut summary = trace::replay(&events, &timeline, &result, report, origin)?;
    let files = origin.stopped(&dir.join("user"), "client.uuid")?;
    let disk = json!({"sha256":hashes(&files),"version":29,"regions":4,"locks_released":true,"identity_same":true,"manifest_bytes":files[Path::new("world3d.bin")].len(),"independent_decode":false});
    summary["hammer_sha256"] = json!(origin.hammer);
    summary["construction_sha256"] = json!(origin.digest);
    ensure!(disk["manifest_bytes"] == result["manifest_bytes"]);
    summary["disk"] = disk;
    report["sha256"] = json!({"events.jsonl":sha256(&events),"result.json":sha256(&raw),
        "stdout.log":sha256(&stdout),"origin.txt":sha256(&marker),"timeline.jsonl":sha256(&timeline)});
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
            visual::pixels(&rgba, shot).with_context(|| format!("operation image {name}"))?;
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
    summary["swaps"] = json!({"binding_rejected":380,"pixel_rejected":380-ambiguous.len(),
        "pixel_ambiguous":ambiguous});
    ensure!(
        ambiguous.is_empty(),
        "Ambiguous operation views: {ambiguous:?}"
    );
    origin.unchanged()?;
    report["audit"] = summary;
    Ok(())
}

#[test]
fn operation_source_ids_and_views_are_unambiguous() {
    assert_eq!(decimal("42").unwrap(), 42);
    for bad in ["+1", "01", "0", "1/2", "1 ", "-1", ""] {
        assert!(decimal(bad).is_err());
    }
    assert_eq!(SHOTS.into_iter().collect::<BTreeSet<_>>().len(), 20);
    assert_ne!(PROFILE, super::PROFILE);
    assert!(claim("1", Path::new("invalid")).is_err());
}

#[test]
#[ignore = "Requires a stopped construction window and the audited CPU operation checkpoint"]
fn review_operation_archives() -> Result<()> {
    let id = env::var("EXA_UTILITY_RUN")?;
    let n = decimal(&id)?;
    let origin = Origin::open(
        n,
        &env::var("EXA_STATION_RUN")?,
        &env::var("EXA_STATION_REPORT_SHA256")?,
    )?;
    let root = target()
        .join("r6-f1b-validation")
        .join(format!("run-{n}"))
        .join("survival");
    let saved = origin.stopped(&root, "1.uuid")?;
    ensure!(saved.len() == 11 && origin.stopped(&root, "1.uuid")? == saved);
    origin.unchanged()
}
