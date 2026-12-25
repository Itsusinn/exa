//! Bind three trusted reports to stopped archives before comparing decoded facts.
use super::*;
use std::env;

const IDENTITY: &str = "client.uuid";

pub(super) fn sha(bytes: &[u8]) -> String {
    let digest = rustls::crypto::aws_lc_rs::cipher_suite::TLS13_AES_128_GCM_SHA256
        .tls13()
        .unwrap()
        .common
        .hash_provider
        .hash(bytes);
    let mut text = String::with_capacity(64);
    for b in digest.as_ref() {
        use std::fmt::Write;
        write!(&mut text, "{b:02x}").unwrap();
    }
    text
}

pub(super) fn hashes(root: &Path, files: &Snapshot) -> Result<Value> {
    let mut result = json!({});
    for (path, (_, data)) in files {
        if !path.extension().is_some_and(|ext| ext == "lock") {
            let key = path
                .strip_prefix(root)?
                .to_str()
                .context("invalid archive name")?;
            result[key.replace('\\', "/")] = json!(sha(data));
        }
    }
    ensure!(result.as_object().unwrap().len() == 11);
    Ok(result)
}

fn ids<'a>(source: &str, runs: &'a str) -> Result<(i64, [&'a str; 2])> {
    let n = i64::from_str_radix(source, 16)?;
    ensure!(n > 0 && source == format!("{n:032x}"));
    let (debug, release) = runs
        .split_once(',')
        .context("expected debug and release IDs")?;
    ensure!(debug != release);
    for id in [debug, release] {
        let uuid = Uuid::parse_str(id)?;
        ensure!(
            uuid.simple().to_string() == id
                && uuid.get_version_num() == 4
                && uuid.get_variant() == uuid::Variant::RFC4122
        );
    }
    Ok((n, [debug, release]))
}

pub(super) fn exited(record: &Value, mode: &str) -> Result<()> {
    ensure!(
        record["host"] == "wgpu"
            && record["mode"] == mode
            && record["timeout"] == false
            && record["exit"] == 0
            && record["window_exit"] == 0
            && record["pid"].as_u64().is_some_and(|n| n > 0)
            && record["pid"] == record["window_pid"],
        "incomplete client exit"
    );
    Ok(())
}

fn operation(report: &Value, root: &Path, disk: &Value, hammer: &str) -> Result<()> {
    exited(report, "native-operation")?;
    ensure!(
        report["passed"] == true
            && report["profile"] == "exa-native-operation-v1"
            && report["adapter"] == "AMD Radeon RX 7900 XTX"
            && report["run"] == root.to_str().context("invalid source directory")?
            && report["audit"]["hammer_sha256"] == hammer
            && report["audit"]["disk"]["sha256"] == *disk
            && report["audit"]["disk"]["identity_same"] == true
            && report["audit"]["disk"]["locks_released"] == true,
        "unbound operation report"
    );
    Ok(())
}

struct Origin<'a> {
    number: i64,
    digest: &'a str,
    disk: Value,
    hammer: String,
}

impl Origin<'_> {
    fn package(&self, report: &Value, profile: &str, after: &Value) -> Result<()> {
        exited(&report["station"], "native-package")?;
        let saved = &report["saved"];
        ensure!(
            report["passed"] == true
                && report["scenario"] == "station"
                && report["profile"] == profile
                && saved["source"] == self.number
                && saved["source_sha256"]
                    .as_str()
                    .is_some_and(|s| s.eq_ignore_ascii_case(self.digest))
                && saved["identity_same"] == true
                && saved["locks_released"] == true
                && saved["hammer_sha256"] == self.hammer
                && saved["before"] == self.disk
                && saved["after"] == *after,
            "unbound {profile} package report"
        );
        Ok(())
    }
}

struct Checkpoint {
    _locks: Vec<File>,
    save: PathBuf,
    files: Snapshot,
    report_path: PathBuf,
    report_file: (SystemTime, Vec<u8>),
    report: Value,
}

impl Checkpoint {
    fn open(target: &Path, id: &str, name: &str, digest: &str) -> Result<Self> {
        let run = target.join(format!("r10-native-{id}"));
        let save = run.join("user");
        local(target, true)?;
        local(&run, true)?;
        local(&save, true)?;
        let report_path = run.join(name);
        let report_file = bounded(&report_path, 2 << 20)?;
        ensure!(
            sha(&report_file.1).eq_ignore_ascii_case(digest),
            "report digest mismatch"
        );
        let report: Value = serde_json::from_slice(&report_file.1)?;
        if name == "native-package.json" {
            let captures = run.join("station");
            local(&captures, true)?;
            let image = captures.join("screen.png");
            let (_, pixels) = bounded(&image, 8 << 20)?;
            let expected = image.to_str().context("invalid capture path")?;
            let command = report["station"]["command"]
                .as_str()
                .context("missing capture command")?;
            ensure!(
                command.contains(&format!(r#""--capture" "{expected}""#))
                    && report["station"]["png"] == sha(&pixels),
                "capture belongs to another run"
            );
        }
        let locks = stopped_with_identity(&save, IDENTITY)?;
        let files = snapshot_with_identity(&save, IDENTITY)?;
        Ok(Self {
            _locks: locks,
            save,
            files,
            report_path,
            report_file,
            report,
        })
    }

    fn unchanged(&self) -> Result<()> {
        ensure!(
            self.files == snapshot_with_identity(&self.save, IDENTITY)?
                && self.report_file == bounded(&self.report_path, 2 << 20)?,
            "audit input changed"
        );
        Ok(())
    }
}

struct Station {
    world: VoxelWorld,
    player: Uuid,
    archive: industry_data::IndustryArchive,
}

impl Station {
    fn read(save: &Path) -> Result<Self> {
        let (world, player) = load_with_identity(save, IDENTITY)?;
        let manifest: Save = rmp_serde::from_slice(&fs::read(save.join("world3d.bin"))?[8..])?;
        let key = manifest.industry_archive.context("missing generation")?;
        let archive =
            industry_data::read(&save.join("world3d.industry").join(format!("{key}.rkyv")))?;
        ensure!(archive.last_update == world.tick && archive.generation == key);
        Ok(Self {
            world,
            player,
            archive,
        })
    }

    fn hammer(&self) -> Result<String> {
        let (_, bag) = self.world.saved_players[self.player.as_bytes()].restore()?;
        let water = bag.slots[0].as_ref().context("missing water")?;
        ensure!(water.item_id == "exa:drinking_water" && water.quantity == BATCH as u32);
        let tool = bag.slots[1].as_ref().context("missing tool")?;
        let instance = tool.instance.context("missing hammer instance")?;
        ensure!(
            tool.item_id == "exa:craft/stone_hammer"
                && tool.quantity == 1
                && instance.durability == 13
                && instance.uuid != [0; 16]
        );
        Ok(sha(&instance.uuid))
    }

    fn compare(&self, other: &Station) -> Result<()> {
        let (a, b) = (&self.world, &other.world);
        ensure!(
            self.player == other.player && a.saved_players == b.saved_players,
            "player facts changed"
        );
        ensure!(
            a.mode() == b.mode() && a.terrain == b.terrain,
            "terrain or equipment changed"
        );
        ensure!(
            a.industry.ledger() == b.industry.ledger()
                && a.industry.revision() == b.industry.revision()
                && a.industry.next_equipment_id() == b.industry.next_equipment_id(),
            "restored ledger changed"
        );
        let mut expected = self.archive.clone();
        ensure!(
            other.archive.generation != expected.generation
                && other.archive.last_update >= expected.last_update,
            "generation reused or timestamp regressed"
        );
        // A new checkpoint advances the clock and allocates a fresh generation.
        expected.generation.clone_from(&other.archive.generation);
        expected.last_update = other.archive.last_update;
        ensure!(expected == other.archive, "industry archive facts changed");
        Ok(())
    }
}

pub(super) fn verify() -> Result<()> {
    let source_id = env::var("EXA_PACKAGE_SOURCE_ID")?;
    let runs = env::var("EXA_PACKAGE_STATION_RUNS")?;
    let (number, ids) = ids(&source_id, &runs)?;
    let digest = env::var("EXA_OPERATION_REPORT_SHA256")?;
    let pair = env::var("EXA_PACKAGE_STATION_SHA256")?;
    let (debug, release) = pair
        .split_once(',')
        .context("missing package report hashes")?;
    let target = Path::new(env!("CARGO_MANIFEST_DIR"))
        .parent()
        .unwrap()
        .parent()
        .unwrap()
        .join("target");
    let source = Checkpoint::open(&target, &source_id, "native-operation.json", &digest)?;
    let disk = hashes(&source.save, &source.files)?;
    ensure!(source.report["audit"]["disk"]["sha256"] == disk);
    let baseline = Station::read(&source.save)?;
    let hammer = baseline.hammer()?;
    operation(
        &source.report,
        source.save.parent().unwrap(),
        &disk,
        &hammer,
    )?;
    let origin = Origin {
        number,
        digest: &digest,
        disk,
        hammer,
    };
    let mut packages = Vec::new();
    let mut generations = BTreeSet::new();
    for ((id, profile), hash) in ids
        .into_iter()
        .zip(["debug", "release"])
        .zip([debug, release])
    {
        let package = Checkpoint::open(&target, id, "native-package.json", hash)?;
        origin.package(
            &package.report,
            profile,
            &hashes(&package.save, &package.files)?,
        )?;
        let written = Station::read(&package.save)?;
        baseline.compare(&written)?;
        ensure!(
            generations.insert(written.archive.generation),
            "reused package generation"
        );
        packages.push(package);
    }
    for checkpoint in packages.iter().chain([&source]) {
        checkpoint.unchanged()?;
    }
    println!("PACKAGE_STATION_AUDIT=PASS debug release (three unchanged checkpoints)");
    Ok(())
}

#[test]
fn canonical_ids_and_report_bindings() -> Result<()> {
    let source = format!("{:032x}", 14);
    let a = Uuid::new_v4().simple().to_string();
    let b = Uuid::new_v4().simple().to_string();
    let pair = format!("{a},{b}");
    ensure!(ids(&source, &pair)? == (14, [a.as_str(), b.as_str()]));
    for bad in [
        a.clone(),
        format!("{a},{a}"),
        format!("{a},{source}"),
        format!("{a},{b},"),
    ] {
        ensure!(ids(&source, &bad).is_err());
    }
    for bad in ["e", "../e", &"0".repeat(32), &source.to_uppercase(), &a] {
        ensure!(ids(bad, &pair).is_err());
    }
    ensure!(sha(b"abc") == "ba7816bf8f01cfea414140de5dae2223b00361a396177a9cb410ff61f20015ad");
    let digest = sha(b"operation");
    let origin = Origin {
        number: 14,
        digest: &digest,
        disk: json!({"world3d.bin":sha(b"old")}),
        hammer: sha(b"hammer"),
    };
    let after = json!({"world3d.bin":sha(b"new")});
    let exit = json!({"mode":"native-package","host":"wgpu","pid":9,"window_pid":9,"timeout":false,"exit":0,"window_exit":0});
    let report = json!({"passed":true,"profile":"debug","scenario":"station","station":exit,
        "saved":{"source":14,"source_sha256":digest.to_uppercase(),"before":origin.disk,"after":after,
        "identity_same":true,"locks_released":true,"hammer_sha256":origin.hammer}});
    origin.package(&report, "debug", &after)?;
    ensure!(origin.package(&report, "release", &after).is_err());
    for field in [
        "/passed",
        "/scenario",
        "/station/window_pid",
        "/station/exit",
        "/station/timeout",
        "/saved/source",
        "/saved/source_sha256",
        "/saved/before",
        "/saved/after",
        "/saved/hammer_sha256",
        "/saved/identity_same",
        "/saved/locks_released",
    ] {
        let mut wrong = report.clone();
        *wrong.pointer_mut(field).unwrap() = Value::Null;
        ensure!(
            origin.package(&wrong, "debug", &after).is_err(),
            "accepted missing {field}"
        );
    }
    let mut op = exit;
    op["mode"] = json!("native-operation");
    op["passed"] = json!(true);
    op["profile"] = json!("exa-native-operation-v1");
    op["adapter"] = json!("AMD Radeon RX 7900 XTX");
    op["run"] = json!("source");
    op["audit"] = json!({"hammer_sha256":origin.hammer,"disk":{"identity_same":true,"locks_released":true,"sha256":origin.disk}});
    operation(&op, Path::new("source"), &origin.disk, &origin.hammer)?;
    ensure!(operation(&op, Path::new("other"), &origin.disk, &origin.hammer).is_err());
    ensure!(operation(&op, Path::new("source"), &after, &origin.hammer).is_err());
    Ok(())
}

#[test]
fn compare_real_checkpoint_writes_and_reject_changed_facts() -> Result<()> {
    let temp = tempfile::tempdir_in(root()?)?;
    let dir = temp.path().join("operation");
    let (mut world, _first_rx) = layout::rehearse(&dir)?;
    for column in [[-1, -1], [-1, 0], [0, -1]] {
        world.ensure_column(column)?;
    }
    let save = dir.join("survival");
    let path = save.join("world3d.bin");
    fs::rename(save.join("1.uuid"), save.join(IDENTITY))?;
    for lock in ["client.uuid.lock", "world3d.bin.lock"] {
        File::create_new(save.join(lock))?;
    }
    // The rehearsal positions feet exactly at block height. Settle the body before comparing saves.
    for _ in 0..6 {
        world.tick();
    }
    world.save(&path)?;
    let first = Station::read(&save)?;
    let files = snapshot_with_identity(&save, IDENTITY)?;
    ensure!(hashes(&save, &files)?.as_object().unwrap().len() == 11);
    ensure!(first.compare(&first).is_err());
    let staging = temp.path().join("r10-native-unverified");
    fs::create_dir(&staging)?;
    let copy = staging.join("user");
    for (path, (_, content)) in &files {
        let dest = copy.join(path.strip_prefix(&save)?);
        fs::create_dir_all(dest.parent().unwrap())?;
        fs::write(dest, content)?;
    }
    let report = staging.join("native-operation.json");
    fs::write(&report, b"{}")?;
    let open =
        |hash: &str| Checkpoint::open(temp.path(), "unverified", "native-operation.json", hash);
    ensure!(open("bad").is_err());
    let checkpoint = open(&sha(b"{}"))?;
    checkpoint.unchanged()?;
    ensure!(stopped_with_identity(&copy, IDENTITY).is_err());
    fs::write(&report, b"[]")?;
    ensure!(checkpoint.unchanged().is_err());
    drop(checkpoint);
    let _released = stopped_with_identity(&copy, IDENTITY)?;
    fs::write(copy.join("unexpected"), b"")?;
    ensure!(snapshot_with_identity(&copy, IDENTITY).is_err());

    let mut second = VoxelWorld::load(&path)?;
    let _rx = join(&mut second, first.player)?;
    second.tick();
    second.save(&path)?;
    let mut written = Station::read(&save)?;
    first.compare(&written)?;
    ensure!(first.archive.last_update < written.archive.last_update);
    written.archive.ledger.utility.pump_mj += 1;
    ensure!(first.compare(&written).is_err());
    written.archive.ledger.utility.pump_mj -= 1;
    written.archive.equipment.pop();
    ensure!(first.compare(&written).is_err());
    written
        .archive
        .equipment
        .clone_from(&first.archive.equipment);
    written.world.saved_players.clear();
    ensure!(first.compare(&written).is_err());
    Ok(())
}
