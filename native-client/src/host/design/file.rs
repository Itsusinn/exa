//! Godot schema 1 contains structural parameters only. Require exact object shapes and preserve domain fields on write.
use exa_protocol::{ColumnDesign, DistillationSpec};
use serde::{de::DeserializeOwned, Deserialize};
use serde_json::value::RawValue;
use std::{
    fs::{self, File},
    io::{self, Read, Write},
    path::Path,
    sync::atomic::{AtomicU64, Ordering},
};

const LIMIT: u64 = 65_536;

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct Document {
    schema: Box<RawValue>,
    design: Box<RawValue>,
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct Column {
    diameter: Box<RawValue>,
    thermo_revision: String,
    spec: Box<RawValue>,
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct Spec {
    trays: Box<RawValue>,
    feed_tray: Box<RawValue>,
    feed_mol_s: Box<RawValue>,
    butane_fraction: Box<RawValue>,
    feed_temperature_k: Box<RawValue>,
    pressure_pa: Box<RawValue>,
    reflux_ratio: Box<RawValue>,
    distillate_fraction: Box<RawValue>,
}

fn invalid() -> io::Error {
    io::Error::new(io::ErrorKind::InvalidData, "设计文件格式、修订或参数无效")
}

// Serde also accepts positional arrays for structs. Require JSON objects at all three levels.
fn object<T: DeserializeOwned>(raw: &str) -> io::Result<T> {
    if !raw.trim_start().starts_with('{') {
        return Err(invalid());
    }
    serde_json::from_str(raw).map_err(|_| invalid())
}

// Godot may write 6.0 or 6e0. Parsing through f64 could round 6.0000000000000001 to 6.
// JSON syntax is valid. Check for a positive integer fitting one byte after shifting the decimal point.
fn integer(raw: &RawValue) -> io::Result<u8> {
    let (digits, exponent) = match raw.get().split_once(['e', 'E']) {
        Some((d, e)) => (d, e.parse::<i64>().map_err(|_| invalid())?),
        None => (raw.get(), 0),
    };
    let (whole, fraction) = digits.split_once('.').unwrap_or((digits, ""));
    let joined = format!("{whole}{fraction}");
    let significant = joined.trim_end_matches('0');
    let zeros = joined.len() - significant.len();
    let shift = exponent
        .checked_add(zeros as i64 - fraction.len() as i64)
        .filter(|n| (0..=2).contains(n))
        .ok_or_else(invalid)?;
    significant
        .parse::<u8>()
        .ok()
        .and_then(|n| n.checked_mul(10u8.pow(shift as u32)))
        .ok_or_else(invalid)
}

// Use the editor's decimal parser to preserve every f64. Default JSON parsing can return
// an adjacent value after a save and incorrectly mark the unchanged report stale.
fn number(raw: &RawValue) -> io::Result<f64> {
    raw.get().parse().map_err(|_| invalid())
}

fn decode(raw: &str) -> io::Result<ColumnDesign> {
    let doc: Document = object(raw)?;
    if integer(&doc.schema)? != 1 {
        return Err(invalid());
    }
    let column: Column = object(doc.design.get())?;
    let spec: Spec = object(column.spec.get())?;
    let design = ColumnDesign {
        diameter: integer(&column.diameter)?,
        thermo_revision: column.thermo_revision,
        spec: DistillationSpec {
            trays: integer(&spec.trays)?,
            feed_tray: integer(&spec.feed_tray)?,
            feed_mol_s: number(&spec.feed_mol_s)?,
            butane_fraction: number(&spec.butane_fraction)?,
            feed_temperature_k: number(&spec.feed_temperature_k)?,
            pressure_pa: number(&spec.pressure_pa)?,
            reflux_ratio: number(&spec.reflux_ratio)?,
            distillate_fraction: number(&spec.distillate_fraction)?,
        },
    };
    design.valid().then_some(design).ok_or_else(invalid)
}

fn regular(path: &Path) -> io::Result<()> {
    if !fs::symlink_metadata(path)?.is_file() {
        return Err(invalid());
    }
    Ok(())
}

pub(super) fn read(path: &Path) -> io::Result<ColumnDesign> {
    regular(path)?;
    let mut raw = String::new();
    if File::open(path)?.take(LIMIT + 1).read_to_string(&mut raw)? > LIMIT as usize {
        return Err(invalid());
    }
    decode(&raw)
}

pub(super) fn save(path: &Path, design: &ColumnDesign) -> io::Result<()> {
    static NEXT: AtomicU64 = AtomicU64::new(0);
    if !design.valid() {
        return Err(invalid());
    }
    if let Err(error) = regular(path) {
        if error.kind() != io::ErrorKind::NotFound {
            return Err(error);
        }
    }
    let bytes = serde_json::to_vec(&serde_json::json!({"schema": 1, "design": design}))?;
    let dir = path.parent().ok_or_else(invalid)?;
    fs::create_dir_all(dir)?;
    let serial = NEXT.fetch_add(1, Ordering::Relaxed);
    let temp = dir.join(format!(".column-{}-{serial}.tmp", std::process::id()));
    publish(path, &temp, &bytes)
}

fn publish(path: &Path, temp: &Path, bytes: &[u8]) -> io::Result<()> {
    if path == temp {
        return Err(invalid());
    }
    let mut file = File::create_new(temp)?;
    let result = (|| {
        file.write_all(bytes)?;
        file.sync_all()?;
        drop(file);
        fs::rename(temp, path)
    })();
    if result.is_err() {
        let _ = fs::remove_file(temp);
    }
    result
}

#[test]
fn nearby_valid_inputs_remain_distinct_after_roundtrip() {
    let mut design = ColumnDesign::default();
    for step in 0..64 {
        let next = |v: f64| f64::from_bits(v.to_bits() + step);
        design.spec.feed_temperature_k = next(330.);
        design.spec.feed_mol_s = next(1.);
        design.spec.pressure_pa = next(400_000.);
        design.spec.butane_fraction = next(0.1);
        design.spec.distillate_fraction = next(0.5);
        design.spec.reflux_ratio = next(2.);
        let raw = serde_json::json!({"schema": 1, "design": design}).to_string();
        assert_eq!(decode(&raw).unwrap(), design, "{raw}");
    }
}

#[test]
fn collision_preserves_both_files_and_failed_rename_cleans_only_own_temp() {
    let dir = super::tests::directory();
    let path = dir.join("design.json");
    let temp = dir.join("reserved.tmp");
    fs::write(&path, "原件").unwrap();
    fs::write(&temp, "他人的文件").unwrap();
    assert!(publish(&path, &temp, b"new").is_err());
    assert!(
        fs::read_to_string(&path).unwrap() == "原件",
        "Original file changed"
    );
    assert!(
        fs::read_to_string(&temp).unwrap() == "他人的文件",
        "Unrelated temporary file changed"
    );
    let own = dir.join("own.tmp");
    assert!(publish(&dir, &own, b"new").is_err());
    assert!(!own.exists());
    assert!(
        fs::read_to_string(&path).unwrap() == "原件",
        "Original file changed"
    );
}
