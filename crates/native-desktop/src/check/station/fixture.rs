//! Compare F0 with its copy and follow the saved index, including unchanged regions.
use crate::check::utility::fixture::{
    names, open_plain, plain, read, single, uuid, Initial, ARCHIVES,
};
use anyhow::{ensure, Context, Result};
use std::{collections::BTreeSet, fs::File, path::Path};

fn directory(path: &Path) -> Result<File> {
    plain(path, true)
}

fn number(name: &str) -> Result<i64> {
    let hex = name
        .strip_prefix("r10-native-")
        .context("invalid directory prefix")?;
    let n = i64::from_str_radix(hex, 16)?;
    ensure!(n > 0 && hex == format!("{n:032x}"));
    Ok(n)
}

pub(in crate::check) fn verify(run: &Path) -> Result<Initial> {
    let n = number(
        run.file_name()
            .and_then(|v| v.to_str())
            .context("missing directory name")?,
    )?;
    let target = Path::new(env!("CARGO_MANIFEST_DIR"))
        .parent()
        .unwrap()
        .parent()
        .unwrap()
        .join("target");
    ensure!(
        run.parent() == Some(target.as_path())
            && std::env::current_dir()?.as_os_str() == run.as_os_str()
    );
    let base = target.join("r6-f0-validation");
    let root = base.join(format!("run-{n}"));
    let _pins = [
        directory(&target)?,
        directory(run)?,
        directory(&base)?,
        directory(&root)?,
    ];
    ensure!(names(run, 2)? == BTreeSet::from(["user".into(), "stdout.log".into()]));
    single(&open_plain(&run.join("stdout.log"), false, true)?)?;
    ensure!(names(&root, 2)? == BTreeSet::from(["started".into(), "survival".into()]));
    ensure!(read(&root.join("started"), 0)?.is_empty());
    let mut files = inspect(&root.join("survival"), true, true)?;
    ensure!(files == inspect(&run.join("user"), true, false)?);
    Ok(Initial {
        identity: files.remove("1.uuid").unwrap(),
        manifest: files.remove("world3d.bin").unwrap(),
    })
}

fn origin(raw: &str, operation_id: i64) -> Result<(i64, &str)> {
    let (number, sha) = raw
        .strip_suffix('\n')
        .and_then(|s| s.split_once('\n'))
        .context("Invalid station origin")?;
    let source: i64 = number.parse()?;
    ensure!(source > 0 && number == source.to_string() && source != operation_id);
    ensure!(sha.len() == 64 && sha.bytes().all(|b| b.is_ascii_hexdigit()));
    Ok((source, sha))
}

pub(in crate::check) fn operation(run: &Path) -> Result<Initial> {
    use ring::digest::{digest, SHA256};
    let n = number(
        run.file_name()
            .and_then(|s| s.to_str())
            .context("Missing operation ID")?,
    )?;
    let target = Path::new(env!("CARGO_MANIFEST_DIR"))
        .parent()
        .unwrap()
        .parent()
        .unwrap()
        .join("target");
    ensure!(
        run.parent() == Some(target.as_path())
            && std::env::current_dir()?.as_os_str() == run.as_os_str()
    );
    let _pins = [directory(&target)?, directory(run)?];
    ensure!(
        names(run, 3)? == BTreeSet::from(["user".into(), "stdout.log".into(), "origin.txt".into()])
    );
    single(&open_plain(&run.join("stdout.log"), false, true)?)?;
    let bytes = read(&run.join("origin.txt"), 96)?;
    let (id, expected) = origin(std::str::from_utf8(&bytes)?, n)?;
    let source = target.join(format!("r10-native-{id:032x}"));
    let _source = directory(&source)?;
    let report = read(&source.join("native-station.json"), 1 << 20)?;
    let user = run.join("user");
    let _user = directory(&user)?;
    ensure!(!names(&user, 9)?.contains(".cache"));
    let mut files = inspect(&user, false, false)?;
    ensure!(files.len() == 11 && files == inspect(&source.join("user"), false, false)?);
    let mut hashes = std::collections::BTreeMap::new();
    for (name, contents) in &files {
        hashes.insert(
            name.clone(),
            (
                contents.len(),
                digest(&SHA256, contents).as_ref().try_into().unwrap(),
            ),
        );
    }
    for (path, key) in [
        ("client.uuid.lock", "1.uuid.lock"),
        ("world3d.bin.lock", "world3d.bin.lock"),
    ] {
        let lock = plain(&user.join(path), false)?;
        single(&lock)?;
        ensure!(lock.metadata()?.len() == 0);
        lock.try_lock()?;
        hashes.insert(key.into(), (0, [0; 32]));
    }
    super::checkpoint::bind(&report, expected, &source, &hashes)?;
    Ok(Initial {
        identity: files.remove("1.uuid").unwrap(),
        manifest: files.remove("world3d.bin").unwrap(),
    })
}

#[test]
fn operation_requires_a_distinct_canonical_source_and_digest() {
    let sha = "ab".repeat(32);
    assert_eq!(
        origin(&format!("1\n{sha}\n"), 2).unwrap(),
        (1, sha.as_str())
    );
    for id in ["0", "-1", "01", "+1", "2", " 1", "1/..", "1\n2"] {
        assert!(origin(&format!("{id}\n{sha}\n"), 2).is_err());
    }
    for tail in [
        "",
        "0\n",
        &sha,
        &format!("{sha}\n\n"),
        &format!("{}g\n", &sha[..63]),
    ] {
        assert!(origin(&format!("1\n{tail}"), 2).is_err());
    }
}

pub(in crate::check) fn saved(
    user: &Path,
    identity: &[u8],
    world: &File,
    client: &File,
) -> Result<Vec<u8>> {
    single(world)?;
    single(client)?;
    let mut files = inspect(user, false, false)?;
    ensure!(files.len() == 11 && files["1.uuid"] == identity);
    Ok(files.remove("world3d.bin").unwrap())
}

fn generation(data: &[u8]) -> Result<&str> {
    ensure!(data.starts_with(b"DNG3D001\xdc\x00\x10\x1d"));
    let mut ids = data
        .windows(38)
        .filter(|s| s.starts_with(b"\xd9\x24") && uuid(&s[2..]));
    let first = ids.next().context("missing archive generation")?;
    ensure!(ids.by_ref().take(4).filter(|s| *s == first).count() == 4 && ids.next().is_none());
    Ok(std::str::from_utf8(&first[2..])?)
}

type Keys = BTreeSet<[i32; 2]>;

// F0 starts with 4 by 4 columns. Movement can load more regions.
fn manifest(data: &[u8], initial: bool) -> Result<(&str, Keys)> {
    let key = generation(data)?;
    ensure!(data.len() >= 140 && data[137] == 0xdc);
    ensure!(data[12..22] == *b"\x93\x00\xcc\x80\x00\xcd\x30\x39\x90\x90");
    let n = usize::from(u16::from_be_bytes(data[138..140].try_into()?));
    let end = 140 + 3 * n;
    ensure!((16..=144).contains(&n) && data.len() >= end + 90);
    let id = &data[22..60];
    let tail = &data[data.len() - 43..];
    ensure!(
        &id[2..] == key.as_bytes()
            && data[60] == 0xc0
            && &data[61..99] == id
            && &data[99..137] == id
            && &data[end..end + 38] == id
            && &data[end + 38..end + 47] == b"\xa8survival"
            && tail[0] == 0x92
            && &tail[1..39] == id
            && tail[39] == 0x93
    );
    let mut columns = BTreeSet::new();
    let mut regions = Keys::new();
    for &[tag, x, z] in data[140..end].as_chunks::<3>().0 {
        let col = [x as i8 as i32, z as i8 as i32];
        ensure!(tag == 0x92 && col.iter().all(|c| (-4..=7).contains(c)));
        ensure!(columns.insert(col));
        regions.insert(col.map(|c| c.div_euclid(16)));
    }
    ensure!(!initial || n == 16);
    for x in 0..4 {
        for z in 0..4 {
            ensure!(columns.contains(&[x, z]));
        }
    }
    Ok((key, regions))
}

fn archive(path: &Path, magic: &[u8; 8], budget: &mut u64) -> Result<Vec<u8>> {
    let data = read(path, (*budget).min(32 << 20))?;
    ensure!(data.len() > 16 && data.starts_with(magic));
    ensure!(u64::from_le_bytes(data[8..16].try_into()?) == (data.len() - 16) as u64);
    *budget -= data.len() as u64;
    Ok(data)
}

// Resolve each relative reference. Unchanged regions can retain an earlier generation.
fn index<'a>(
    body: &'a [u8],
    key: &str,
    mut regions: Keys,
    initial: bool,
) -> Result<Vec<(String, &'a [u8])>> {
    let count = regions.len();
    let start = (36 * (count + 1)).next_multiple_of(8);
    let size = start + count * 24 + 32;
    ensure!(body.len() == size && body.starts_with(key.as_bytes()));
    let root = &body[size - 32..];
    let tick = u64::from_le_bytes(root[8..16].try_into()?);
    ensure!(
        root[..8] == 12345_u64.to_le_bytes()
            && tick <= i64::MAX as u64
            && root[16..20] == 164_i32.to_le_bytes()
            && root[20..24] == (16 - size as i32).to_le_bytes()
            && root[24..28] == (-24 * (count as i32 + 1)).to_le_bytes()
            && root[28..] == (count as u32).to_le_bytes()
    );
    let mut result = Vec::new();
    for i in 0..count {
        let pos = start + 24 * i;
        let r = &body[pos..pos + 24];
        let x = i32::from_le_bytes(r[..4].try_into()?);
        let z = i32::from_le_bytes(r[4..8].try_into()?);
        ensure!(regions.remove(&[x, z]));
        let offset = i32::from_le_bytes(r[12..16].try_into()?);
        let at = 36 * (i + 1);
        ensure!(r[8..12] == 164_i32.to_le_bytes() && offset == at as i32 - pos as i32 - 8);
        ensure!(u64::from_le_bytes(r[16..].try_into()?) <= tick);
        let id = &body[at..at + 36];
        ensure!(uuid(id) && (!initial || id == key.as_bytes()));
        result.push((format!("r-{x}-{z}-{}.rkyv", std::str::from_utf8(id)?), id));
    }
    Ok(result)
}

pub(super) type Files = std::collections::BTreeMap<String, Vec<u8>>;

fn inspect(root: &Path, initial: bool, source: bool) -> Result<Files> {
    let _dir = directory(root)?;
    let mut files = Files::new();
    let mut top = names(root, 10)?;
    let name = if source { "1.uuid" } else { "client.uuid" };
    if !initial {
        top.remove(".cache");
    }
    ensure!(top.remove("world3d.bin") && top.remove(name));
    if !initial {
        ensure!(top.remove("world3d.bin.lock") && top.remove("client.uuid.lock"));
    }
    let identity = read(&root.join(name), 36)?;
    ensure!(uuid(&identity));
    let hex = std::str::from_utf8(&identity)?.replace('-', "");
    let player = u128::from_str_radix(&hex, 16)?.to_be_bytes();
    let data = read(&root.join("world3d.bin"), (1 << 20) - 1)?;
    let (key, regions) = manifest(&data, initial)?;
    ensure!(regions.len() == if initial { 1 } else { 4 });
    let main = format!("{key}.rkyv");
    let mut budget = (128 << 20) - data.len() as u64 - 36;
    for (ext, magic) in ARCHIVES {
        let name = format!("world3d.{ext}");
        ensure!(top.remove(&name));
        let dir = root.join(&name);
        let _pin = directory(&dir)?;
        let mut entries = names(&dir, 5)?;
        ensure!(entries.remove(&main));
        let bytes = archive(&dir.join(&main), magic, &mut budget)?;
        let body = &bytes[16..];
        match ext {
            "chunks" => {
                for (file, id) in index(body, key, regions.clone(), initial)? {
                    ensure!(entries.remove(&file));
                    let region = archive(&dir.join(&file), b"DNGCHK01", &mut budget)?;
                    let body = &region[16..];
                    ensure!(body.len() >= 84 && &body[..36] == id);
                    let at = body.len() - 48;
                    ensure!(
                        body[at..at + 4] == 3_u32.to_le_bytes()
                            && body[at + 16..at + 24] == 12345_u64.to_le_bytes()
                    );
                    ensure!(
                        body[at + 24..at + 28] == 164_i32.to_le_bytes()
                            && body[at + 28..at + 32] == (-24 - at as i32).to_le_bytes()
                    );
                    files.insert(format!("{name}/{file}"), region);
                }
            }
            "players" => ensure!(body.windows(16).filter(|w| *w == player).count() == 1),
            _ => ensure!(body.windows(36).any(|w| w == key.as_bytes())),
        }
        ensure!(entries.is_empty());
        files.insert(format!("{name}/{main}"), bytes);
    }
    ensure!(top.is_empty());
    files.insert("1.uuid".into(), identity);
    files.insert("world3d.bin".into(), data);
    ensure!(!initial || files.len() == 8);
    Ok(files)
}

#[test]
fn canonical_run() {
    for n in [1, i64::MAX] {
        assert_eq!(number(&format!("r10-native-{n:032x}")).unwrap(), n);
    }
    for id in [
        "0",
        "01",
        "00000000000000000000000000000000",
        "0000000000000000000000000000000A",
        "00000000000000008000000000000000",
    ] {
        assert!(number(&format!("r10-native-{id}")).is_err());
    }
}
