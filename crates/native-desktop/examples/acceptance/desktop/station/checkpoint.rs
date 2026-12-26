//! Inspect the stopped station in a CPU run and its isolated package copy.
use super::*;
use std::collections::{BTreeMap, BTreeSet};

pub(super) type Files = BTreeMap<PathBuf, Vec<u8>>;

// Crossing x=32 and z=32 expands the union of near columns beyond the initial 4 by 4 area.
// The exact crossing position determines whether the last corner is explored.
pub(super) fn saved(data: &[u8]) -> Result<&str> {
    ensure!(data.len() >= 230 && data[137] == 0xdc);
    let count = usize::from(u16::from_be_bytes([data[138], data[139]]));
    ensure!((63..=64).contains(&count));
    let end = 140 + 3 * count;
    ensure!(end + 90 <= data.len());
    let mut columns = BTreeSet::new();
    for &[tag, x, z] in data[140..end].as_chunks::<3>().0 {
        let (x, z) = (x as i8, z as i8);
        ensure!(tag == 0x92 && (-2..=5).contains(&x) && (-2..=5).contains(&z));
        ensure!(columns.insert((x, z)));
    }
    columns.insert((5, -2));
    ensure!(
        columns.len() == 64,
        "incomplete near coverage along the station route"
    );
    let generation = archive::canonical(&data[24..60])?;
    let reference = &data[22..60];
    ensure!(data
        .starts_with(b"DNG3D001\xdc\x00\x10\x1d\x93\x00\xcc\x80\x00\xcd\x30\x39\x90\x90\xd9\x24"));
    ensure!(data[60] == 0xc0 && &data[61..99] == reference && &data[99..137] == reference);
    ensure!(&data[end..end + 38] == reference && &data[end + 38..end + 47] == b"\xa8survival");
    let tail = &data[data.len() - 43..];
    ensure!(tail[0] == 0x92 && &tail[1..39] == reference && tail[39] == 0x93);
    Ok(generation)
}

fn industry(body: &[u8]) -> Result<()> {
    let mut total = 0;
    for (kind, count) in [
        ("tank", 2),
        ("pipe", 1),
        ("pump", 1),
        ("valve", 1),
        ("water_intake", 1),
        ("water_purifier", 1),
        ("cable", 7),
        ("generator", 1),
    ] {
        let name = format!("game:{kind}");
        let n = body
            .windows(name.len())
            .filter(|w| *w == name.as_bytes())
            .count();
        ensure!(n == count);
        total += n;
    }
    ensure!(body.windows(5).filter(|w| *w == b"game:").count() == total);
    Ok(())
}

// Follow DNGPLY01 relative pointers from the player, inventory and item name fields.
fn player(body: &[u8], identity: &[u8]) -> Result<()> {
    archive::player(body, identity)?;
    ensure!((132..=65536).contains(&body.len()));
    let word = |p: usize| -> Result<u32> {
        Ok(u32::from_le_bytes(
            body.get(p..p + 4)
                .context("truncated player field")?
                .try_into()?,
        ))
    };
    let pointer = |p: usize| -> Result<usize> {
        p.checked_add_signed(word(p)? as i32 as isize)
            .context("invalid player pointer")
    };
    let root = body.len() - 12;
    ensure!(word(root)? == 1 && word(root + 8)? == 1);
    let p = pointer(root + 4)?;
    ensure!(p.checked_add(120) == Some(root) && word(p)? == 1);
    let hex = archive::canonical(identity)?.replace('-', "");
    ensure!(body[p + 4..p + 20] == u128::from_str_radix(&hex, 16)?.to_be_bytes());
    ensure!(body[p + 96] == 1 && word(p + 100)? == 100_f32.to_bits());
    let expected = [30.5, 48., 34.5];
    for (i, value) in expected.into_iter().enumerate() {
        let at = p + 40 + 8 * i;
        let pos = f64::from_le_bytes(body[at..at + 8].try_into()?);
        ensure!((pos - value).abs() <= 0.09);
    }
    let entries: &[(u8, u32)] = &[(0, 11), (1, 1), (2, 1), (3, 2), (4, 7), (6, 17)];
    let start = pointer(p + 104)?;
    ensure!(
        word(p + 108)? as usize == entries.len()
            && start
                .checked_add(16 * entries.len())
                .is_some_and(|end| end <= p)
    );
    for (i, &(slot, count)) in entries.iter().enumerate() {
        let row = start + i * 16;
        ensure!(body[row] == slot && word(row + 12)? == count);
        let key = match slot {
            0 => "exa:drinking_water",
            1 => "exa:craft/stone_hammer",
            2 => "exa:ration",
            3 => "exa:bandage",
            4 => "exa:pipe",
            6 => "exa:utility/cable",
            _ => unreachable!(),
        }
        .as_bytes();
        // Eight-byte names like exa:wood and exa:pipe can be inline.
        if key.len() == 8 && &body[row + 4..row + 12] == key {
            continue;
        }
        let name = pointer(row + 8)?
            .checked_sub(4)
            .context("invalid item name pointer")?;
        ensure!(name < start);
        let len = archived_length(word(row + 4)?)?;
        ensure!(len <= start - name);
        let text = &body[name..name + len];
        if slot == 1 {
            hammer_digest(text)?;
        } else {
            ensure!(text == key);
        }
    }
    Ok(())
}

// Little-endian rkyv 0.8 strings reserve two tag bits in the first length byte.
fn archived_length(word: u32) -> Result<usize> {
    ensure!(word & 0xc0 == 0x80);
    let len = (word & 0x3f) | ((word >> 8) << 6);
    ensure!(len > 8);
    Ok(len as usize)
}

#[test]
fn length_spans_tag_bits() {
    for (word, len) in [(0x89, 9), (0xbf, 63), (0x180, 64), (0x183, 67)] {
        assert_eq!(archived_length(word).unwrap(), len);
    }
    for word in [0x88, 0x3f, 0xc0, 0x140] {
        assert!(archived_length(word).is_err());
    }
}

fn hammer_digest(key: &[u8]) -> Result<String> {
    let hex = std::str::from_utf8(key)?
        .strip_prefix("instance:")
        .and_then(|v| v.strip_suffix(":13:exa:craft/stone_hammer"))
        .context("hammer kind or durability mismatch")?;
    let uuid = u128::from_str_radix(hex, 16)?;
    ensure!(uuid != 0 && format!("{uuid:032x}") == hex);
    Ok(sha256(&uuid.to_be_bytes()))
}

#[test]
fn hammer_is_bound_to_bytes_wear_and_kind() -> Result<()> {
    let key = "instance:000000000000000000000000000000ab:13:exa:craft/stone_hammer";
    assert_eq!(
        hammer_digest(key.as_bytes())?,
        sha256(&171u128.to_be_bytes())
    );
    for bad in [
        key.replace("ab", "00"),
        key.replace("ab", "AB"),
        key.replace("ab", "a"),
        key.replace(":13:", ":12:"),
        key.replace("stone", "iron"),
        format!("{key}x"),
    ] {
        assert!(hammer_digest(bad.as_bytes()).is_err());
    }
    Ok(())
}

pub(super) fn snapshot_with_identity(root: &Path, identity: &str) -> Result<Files> {
    let mut names = BTreeSet::from([identity.to_owned(), "world3d.bin".into()]);
    names.extend(archive::KINDS.map(|(k, _)| format!("world3d.{k}")));
    names.extend(["world3d.bin.lock".into(), format!("{identity}.lock")]);
    if root.join(".cache").try_exists()? {
        cache(&root.join(".cache"), 0, &mut 16384)?;
        names.insert(".cache".into());
    }
    exact(root, names)?;
    let player = read(&root.join(identity), 36)?;
    archive::canonical(&player)?;
    let data = read(&root.join("world3d.bin"), (1 << 20) - 1)?;
    let generation = saved(&data)?;
    let index = format!("{generation}.rkyv");
    let mut files = Files::new();
    let mut left = 128_u64 << 20;
    for (kind, magic) in archive::KINDS {
        let rel = PathBuf::from(format!("world3d.{kind}"));
        let dir = root.join(&rel);
        let _pin = directory(&dir)?;
        let bytes = read(&dir.join(&index), left.min(32 << 20))?;
        left -= bytes.len() as u64;
        let body = archive::payload(&bytes, magic)?;
        let mut expected = BTreeSet::from([index.clone()]);
        match kind {
            "chunks" => {
                for (name, key) in regions(body, generation, Phase::Saved)? {
                    let part = read(&dir.join(&name), left.min(32 << 20))?;
                    left -= part.len() as u64;
                    chunk(archive::payload(&part, b"DNGCHK01")?, key)?;
                    files.insert(rel.join(&name), part);
                    expected.insert(name);
                }
            }
            "players" => self::player(body, &player)?,
            _ => {
                ensure!(body.windows(36).any(|w| w == generation.as_bytes()));
                if kind == "industry" {
                    industry(body)?;
                }
            }
        }
        exact(&dir, expected)?;
        files.insert(rel.join(&index), bytes);
    }
    files.insert("world3d.bin".into(), data);
    files.insert("client.uuid".into(), player);
    ensure!(files.len() == 11);
    Ok(files)
}
pub(super) fn hashes(files: &Files) -> Value {
    let mut out = json!({});
    for (path, bytes) in files {
        out[path.to_string_lossy().replace('\\', "/")] = json!(sha256(bytes));
    }
    out
}

pub(super) fn hammer_hash(current: &Files) -> Result<String> {
    let generation = saved(&current[Path::new("world3d.bin")])?;
    let path = PathBuf::from("world3d.players").join(format!("{generation}.rkyv"));
    let body = archive::payload(&current[&path], b"DNGPLY01")?;
    ensure!(body.len() <= 65536);
    let mut keys = body
        .windows(9)
        .enumerate()
        .filter(|(_, w)| *w == b"instance:");
    let (at, _) = keys.next().context("missing hammer in player archive")?;
    ensure!(keys.next().is_none());
    let len = b"instance:".len() + 32 + b":13:exa:craft/stone_hammer".len();
    hammer_digest(body.get(at..at + len).context("truncated instance")?)
}
