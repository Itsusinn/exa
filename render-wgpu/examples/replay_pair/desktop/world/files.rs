use super::*;
use std::os::windows::fs::OpenOptionsExt;

const ARCHIVES: [(&str, &[u8; 8]); 5] = [
    ("world3d.chunks", b"DNGREG01"),
    ("world3d.players", b"DNGPLY01"),
    ("world3d.entities", b"DNGENT01"),
    ("world3d.industry", b"DNGIND08"),
    ("world3d.frontier", b"DNGFRT01"),
];

#[derive(Clone, Copy, PartialEq, Eq)]
enum Run {
    Survival,
    Industry,
    Horizon,
    Life,
    Aid,
}

impl Run {
    fn report(self) -> &'static str {
        match self {
            Self::Survival => "native-world.json",
            Self::Industry => "native-industry.json",
            Self::Horizon => "native-horizon.json",
            Self::Life => "native-life.json",
            Self::Aid => "native-aid.json",
        }
    }

    fn shots(self) -> &'static [&'static str] {
        match self {
            Self::Survival => &SHOTS,
            Self::Industry => &super::super::industry::SHOTS,
            Self::Horizon => &super::super::horizon::SHOTS,
            Self::Life => &super::super::life::SHOTS,
            Self::Aid => &super::super::aid::SHOTS,
        }
    }

    fn design(self, level: usize, name: &str) -> bool {
        self == Self::Industry && level == 0 && name == "column-design.json"
    }

    fn root_file(self, name: &str) -> bool {
        matches!(name, "stdout.log" | "exit.txt") || name == self.report()
    }

    fn expected(self) -> std::collections::BTreeSet<&'static str> {
        self.shots()
            .iter()
            .copied()
            .chain(["events.jsonl", "result.json"])
            .collect()
    }
}

pub(super) fn inventory(dir: &Path) -> Result<()> {
    inventory_for(dir, Run::Survival)
}

fn inventory_for(dir: &Path, run: Run) -> Result<()> {
    for p in dir.ancestors() {
        local(p)?;
    }
    for item in fs::read_dir(dir)? {
        let item = item?;
        local(&item.path())?;
        let ty = item.file_type()?;
        match item.file_name().to_str() {
            Some("out" | "user") if ty.is_dir() => {}
            Some(n) if ty.is_file() && run.root_file(n) => {}
            _ => anyhow::bail!("unexpected run directory entry"),
        }
    }
    ensure!(read(&dir.join("exit.txt"), 8)? == b"0\n");
    let out = dir.join("out");
    local(&out)?;
    let mut expected = run.expected();
    for item in fs::read_dir(out)? {
        let item = item?;
        local(&item.path())?;
        ensure!(
            item.file_type()?.is_file()
                && item
                    .file_name()
                    .to_str()
                    .is_some_and(|n| expected.remove(n))
        );
    }
    ensure!(expected.is_empty(), "missing run evidence");
    Ok(())
}

fn uuid(bytes: &[u8]) -> bool {
    bytes.len() == 36
        && bytes[14] == b'4'
        && matches!(bytes[19], b'8' | b'9' | b'a' | b'b')
        && bytes.iter().enumerate().all(|(i, &b)| {
            if matches!(i, 8 | 13 | 18 | 23) {
                b == b'-'
            } else {
                b.is_ascii_hexdigit() && !b.is_ascii_uppercase()
            }
        })
}

// Allow only saves and AMD caches under isolated HOME. Check each level before descent.
fn user_tree(dir: &Path, level: usize, left: &mut usize, run: Run) -> Result<()> {
    local(dir)?;
    for item in fs::read_dir(dir)? {
        *left = left.checked_sub(1).context("too many isolated files")?;
        let item = item?;
        let path = item.path();
        local(&path)?;
        let name = item.file_name();
        let name = name.to_str().context("invalid file name")?;
        if item.file_type()?.is_dir() {
            match (level, name) {
                (0, ".cache") | (1, "AMD") | (2, "DxcCache" | "VkCache") => {
                    user_tree(&path, level + 1, left, run)?;
                }
                (0, n) if ARCHIVES.iter().any(|(a, _)| *a == n) => user_tree(&path, 4, left, run)?,
                _ => anyhow::bail!("unexpected user subdirectory"),
            }
        } else {
            ensure!(item.file_type()?.is_file());
            match (level, name) {
                (0, "client.uuid" | "world3d.bin" | "client.uuid.lock" | "world3d.bin.lock") => {}
                _ if run.design(level, name) => {}
                (3, n)
                    if n.strip_suffix(".parc").is_some_and(|s| {
                        !s.is_empty() && s.bytes().all(|c| c.is_ascii_hexdigit() || c == b'.')
                    }) => {}
                (4, n) if n.ends_with(".rkyv") && item.metadata()?.len() > 16 => {}
                _ => anyhow::bail!("unexpected user file"),
            }
        }
    }
    Ok(())
}

fn lock(path: &Path) -> Result<File> {
    local(path)?;
    let file = File::options().read(true).share_mode(0).open(path)?;
    ensure!(file.metadata()?.len() == 0);
    file.try_lock().context("lock still held after exit")?;
    Ok(file)
}

// Extract the five repeated fixed-length archive generations from MessagePack. Never build paths from the manifest.
pub(in super::super) fn generation(manifest: &[u8]) -> Result<&[u8]> {
    ensure!(
        manifest.starts_with(b"DNG3D001\xdc\x00\x10\x1d"),
        "invalid world header or version"
    );
    let mut ids = manifest
        .windows(38)
        .filter(|w| w.starts_with(b"\xd9\x24") && uuid(&w[2..]));
    let first = ids.next().context("missing archive generation")?;
    ensure!(
        ids.filter(|id| *id == first).count() == 4,
        "inconsistent archive generations"
    );
    Ok(&first[2..])
}

#[test]
fn rejects_wrong_version_mixed_generation_and_invalid_identity() {
    let id = b"01234567-89ab-4cde-8abc-0123456789ab";
    assert!(uuid(id));
    assert!(!uuid(b"01234567-89ab-4cde-fabc-0123456789ab"));
    let mut data = b"DNG3D001\xdc\x00\x10\x1d".to_vec();
    for _ in 0..5 {
        data.extend_from_slice(b"\xd9\x24");
        data.extend_from_slice(id);
    }
    assert_eq!(generation(&data).unwrap(), id);
    data[11] = 28;
    assert!(generation(&data).is_err());
    data[11] = 29;
    *data.last_mut().unwrap() = b'1';
    assert!(generation(&data).is_err());
}

pub(super) fn saved(user: &Path) -> Result<Value> {
    saved_for(user, Run::Survival)
}

pub(in super::super) fn aid_files(dir: &Path) -> Result<Value> {
    inventory_for(dir, Run::Aid)?;
    saved_for(&dir.join("user"), Run::Aid)
}

pub(in super::super) fn life_files(dir: &Path) -> Result<Value> {
    inventory_for(dir, Run::Life)?;
    saved_for(&dir.join("user"), Run::Life)
}

pub(in super::super) fn horizon_files(dir: &Path) -> Result<Value> {
    inventory_for(dir, Run::Horizon)?;
    saved_for(&dir.join("user"), Run::Horizon)
}

pub(in super::super) fn industry_files(dir: &Path) -> Result<Value> {
    inventory_for(dir, Run::Industry)?;
    let user = dir.join("user");
    let mut disk = saved_for(&user, Run::Industry)?;
    disk["design"] = super::super::industry::saved_design(&user, 6)?;
    disk["player_uuid_bytes_match"] = json!(true);
    disk["industry_kind_bytes_match"] = json!(true);
    Ok(disk)
}

fn saved_for(user: &Path, run: Run) -> Result<Value> {
    user_tree(user, 0, &mut 16384, run)?;
    let _world = lock(&user.join("world3d.bin.lock"))?;
    let _client = lock(&user.join("client.uuid.lock"))?;
    let identity = read(&user.join("client.uuid"), 37)?;
    ensure!(
        identity.strip_suffix(b"\n").is_some_and(uuid),
        "invalid identity format"
    );
    let manifest = read(&user.join("world3d.bin"), (1 << 20) - 1)?;
    let id = generation(&manifest)?;
    let mut hashes = json!({});
    let mut remaining = 128_u64 << 20;
    if run == Run::Aid {
        hashes["client.uuid"] = json!(sha256(&identity));
        hashes["world3d.bin"] = json!(sha256(&manifest));
    }
    for (dir, magic) in ARCHIVES {
        let mut found = false;
        for item in fs::read_dir(user.join(dir))? {
            let item = item?;
            if run == Run::Aid {
                ensure!(hashes.as_object().unwrap().len() < 11);
                let file = item.file_name();
                let name = file.to_str().context("Invalid archive name")?;
                ensure!(name.ends_with(".rkyv"));
                let bytes = read(&item.path(), remaining.min(32 << 20))?;
                remaining -= bytes.len() as u64;
                hashes[format!("{dir}/{name}")] = json!(sha256(&bytes));
            }
            if item
                .file_name()
                .to_str()
                .and_then(|n| n.strip_suffix(".rkyv"))
                .map(str::as_bytes)
                == Some(id)
            {
                local(&item.path())?;
                let mut header = [0; 8];
                File::open(item.path())?.read_exact(&mut header)?;
                ensure!(!found && &header == magic, "archive header mismatch");
                if run == Run::Industry && matches!(dir, "world3d.players" | "world3d.industry")
                    || matches!(run, Run::Horizon | Run::Life | Run::Aid)
                        && dir == "world3d.players"
                {
                    let bytes = read(&item.path(), 16 << 20)?;
                    archive(&bytes, &identity, dir == "world3d.players")?;
                }
                found = true;
            }
        }
        ensure!(found, "missing archive {dir}");
    }
    let mut disk = json!({"version":29, "manifest_bytes":manifest.len(),"archive_headers":5,
        "uuid_v4":true,"locks_released":true,"independent_decode":false});
    if run == Run::Aid {
        ensure!(hashes.as_object().unwrap().len() == 11);
        disk["sha256"] = hashes;
    }
    Ok(disk)
}

// Check the fixed header, payload length and byte markers. Reopen the world for structural decoding.
fn archive(bytes: &[u8], identity: &[u8], player: bool) -> Result<()> {
    ensure!(bytes.len() > 16);
    let length = u64::from_le_bytes(bytes[8..16].try_into()?);
    let payload = &bytes[16..];
    ensure!(length == payload.len() as u64);
    if player {
        let hex = std::str::from_utf8(identity)?.trim_end().replace('-', "");
        let id = hex
            .as_bytes()
            .as_chunks::<2>()
            .0
            .iter()
            .map(|pair| Ok(u8::from_str_radix(std::str::from_utf8(pair)?, 16)?))
            .collect::<Result<Vec<_>>>()?;
        ensure!(
            id.len() == 16 && payload.windows(16).filter(|w| *w == id).count() == 1,
            "identity differs from player archive"
        );
    } else {
        for kind in [b"game:tank", b"game:pump"] {
            ensure!(
                payload.windows(kind.len()).any(|w| w == kind),
                "missing device name in industry archive"
            );
        }
    }
    Ok(())
}

#[test]
fn rejects_cross_mode_reports_shots_and_design_paths() {
    for (run, other, shot) in [
        (Run::Industry, Run::Survival, "meter.png"),
        (Run::Survival, Run::Industry, "inventory.png"),
    ] {
        assert!(run.root_file(run.report()));
        assert!(!run.root_file(other.report()));
        assert!(run.expected().remove(shot));
        assert!(!other.expected().remove(shot));
        assert_eq!(run.design(0, "column-design.json"), run == Run::Industry);
        assert!(!run.design(1, "column-design.json"));
        for file in [
            "../column-design.json",
            "column-design.json.tmp",
            "cert.der",
        ] {
            assert!(!run.design(0, file));
        }
    }
}

#[test]
fn rejects_wrong_uuid_missing_kind_and_truncated_payload() -> Result<()> {
    let id = b"01234567-89ab-4cde-8abc-0123456789ab\n";
    let mut data = b"DNGPLY01".to_vec();
    data.extend(16u64.to_le_bytes());
    data.extend(0x0123456789ab4cde8abc0123456789ab_u128.to_be_bytes());
    archive(&data, id, true)?;
    data[16] ^= 1;
    assert!(archive(&data, id, true).is_err());
    let mut data = b"DNGIND08".to_vec();
    data.extend(18u64.to_le_bytes());
    data.extend(b"game:tankgame:pump");
    archive(&data, id, false)?;
    assert!(archive(&data[..33], id, false).is_err());
    data[16] ^= 1;
    assert!(archive(&data, id, false).is_err());
    Ok(())
}
