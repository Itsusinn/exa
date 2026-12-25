//! Reuse read-only checks and v29 layout from check/utility/fixture. F0 lacks the D2 start marker.
use anyhow::{ensure, Context, Result};
use std::{
    collections::BTreeSet,
    fs::{self, File},
    io::Read,
    path::Path,
};

pub(super) const ARCHIVES: [(&str, &[u8; 8]); 5] = [
    ("chunks", b"DNGREG01"),
    ("players", b"DNGPLY01"),
    ("entities", b"DNGENT01"),
    ("industry", b"DNGIND08"),
    ("frontier", b"DNGFRT01"),
];

fn lower(b: u8) -> bool {
    matches!(b, b'0'..=b'9' | b'a'..=b'f')
}

pub(super) fn uuid(bytes: &[u8]) -> bool {
    bytes.len() == 36
        && bytes.iter().enumerate().all(|(i, &b)| match i {
            8 | 13 | 18 | 23 => b == b'-',
            14 => b == b'4',
            19 => matches!(b, b'8' | b'9' | b'a' | b'b'),
            _ => lower(b),
        })
}

// Verify open handles. Hold directories throughout inspection to prevent replacement after name checks.
pub(super) fn plain(path: &Path, dir: bool) -> Result<File> {
    let mut options = File::options();
    options.read(true);
    #[cfg(windows)]
    {
        use std::os::windows::fs::OpenOptionsExt;
        const NO_FOLLOW: u32 = 0x0020_0000;
        const BACKUP_SEMANTICS: u32 = 0x0200_0000;
        if dir {
            options
                .access_mode(0x80)
                .share_mode(3)
                .custom_flags(NO_FOLLOW | BACKUP_SEMANTICS);
        } else {
            options.share_mode(1).custom_flags(NO_FOLLOW);
        }
    }
    ensure!(!fs::symlink_metadata(path)?.is_symlink());
    let file = options.open(path)?;
    let m = file.metadata()?;
    ensure!(if dir { m.is_dir() } else { m.is_file() });
    #[cfg(windows)]
    {
        use std::os::windows::fs::MetadataExt;
        ensure!(m.file_attributes() & 0x400 == 0);
    }
    Ok(file)
}

#[cfg(windows)]
pub(super) fn single(file: &File) -> Result<()> {
    use std::os::windows::io::{AsRawHandle, RawHandle};
    #[repr(C)]
    #[derive(Default)]
    struct Standard {
        allocation: i64,
        end: i64,
        links: u32,
        delete: u8,
        directory: u8,
    }
    #[link(name = "kernel32")]
    unsafe extern "system" {
        fn GetFileInformationByHandleEx(
            file: RawHandle,
            class: i32,
            buffer: *mut Standard,
            len: u32,
        ) -> i32;
    }
    let mut info = Standard::default();
    // SAFETY: FileStandardInfo uses a live file handle and a sufficiently large writable buffer.
    let ok = unsafe {
        GetFileInformationByHandleEx(
            file.as_raw_handle(),
            1,
            &mut info,
            size_of::<Standard>() as u32,
        )
    };
    ensure!(ok != 0 && info.links == 1 && info.delete == 0 && info.directory == 0);
    Ok(())
}

#[cfg(unix)]
pub(super) fn single(file: &File) -> Result<()> {
    use std::os::unix::fs::MetadataExt;
    ensure!(file.metadata()?.nlink() == 1);
    Ok(())
}

pub(super) fn read(path: &Path, limit: u64) -> Result<Vec<u8>> {
    let f = plain(path, false)?;
    single(&f)?;
    let n = f.metadata()?.len();
    ensure!(n <= limit);
    let mut data = Vec::new();
    f.take(n + 1).read_to_end(&mut data)?;
    ensure!(data.len() as u64 == n);
    Ok(data)
}

pub(super) fn names(path: &Path, max: usize) -> Result<BTreeSet<String>> {
    let _pin = plain(path, true)?;
    let mut names = BTreeSet::new();
    for entry in fs::read_dir(path)? {
        let name = entry?
            .file_name()
            .into_string()
            .map_err(|_| anyhow::anyhow!("Invalid file name"))?;
        ensure!(names.len() < max && name.is_ascii() && name.len() < 96 && names.insert(name));
    }
    Ok(names)
}

fn generation(data: &[u8]) -> Result<&str> {
    ensure!(data.starts_with(b"DNG3D001\xdc\x00\x10\x1d"));
    let mut ids = data
        .windows(38)
        .filter(|s| s.starts_with(b"\xd9\x24") && uuid(&s[2..]));
    let first = ids.next().context("Missing archive generation")?;
    ensure!(ids.by_ref().take(4).filter(|s| *s == first).count() == 4 && ids.next().is_none());
    Ok(std::str::from_utf8(&first[2..])?)
}

pub(super) fn pin(path: &Path) -> Result<File> {
    plain(path, true)
}

pub(super) fn lock(path: &Path) -> Result<File> {
    let f = plain(path, false)?;
    single(&f)?;
    ensure!(f.metadata()?.len() == 0);
    f.try_lock()?;
    Ok(f)
}

type Keys = BTreeSet<[i32; 2]>;

// The shore starts with 4 by 4 columns. Derive the region set from the manifest as players cross boundaries.
pub(super) fn manifest(data: &[u8], initial: bool, sandbox: bool) -> Result<(&str, Keys)> {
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
            && data[end + 38..].starts_with(if sandbox {
                b"\xa7sandbox"
            } else {
                b"\xa8survival"
            })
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
    if sandbox {
        let expected: BTreeSet<_> = (-4..=5)
            .flat_map(|x| (-2..=4).map(move |z| [x, z]))
            .collect();
        ensure!(columns == expected, "Unexpected sandbox column set");
        return Ok((key, regions));
    }
    ensure!(!initial || n == 16);
    for x in 0..4 {
        for z in 0..4 {
            ensure!(columns.contains(&[x, z]));
        }
    }
    Ok((key, regions))
}

pub(super) fn archive(path: &Path, magic: &[u8; 8], budget: &mut u64) -> Result<Vec<u8>> {
    let data = read(path, (*budget).min(32 << 20))?;
    ensure!(data.len() > 16 && data.starts_with(magic));
    ensure!(u64::from_le_bytes(data[8..16].try_into()?) == (data.len() - 16) as u64);
    *budget -= data.len() as u64;
    Ok(data)
}

// Decode each Reference relative pointer. Unchanged regions may retain older generations at shutdown.
pub(super) fn index<'a>(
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

pub(super) fn inspect(root: &Path, initial: bool) -> Result<Files> {
    inspect_save(root, initial, Some("1.uuid"), false)
}

pub(super) fn inspect_window(root: &Path) -> Result<Files> {
    inspect_save(root, false, Some("client.uuid"), false)
}

pub(super) fn circuit(root: &Path, fresh: bool) -> Result<Files> {
    inspect_save(root, fresh, (!fresh).then_some("1.uuid"), true)
}

// Normalize the identity name in memory so only the copy uses the F1c layout.
fn inspect_save(root: &Path, initial: bool, account: Option<&str>, sandbox: bool) -> Result<Files> {
    let _dir = pin(root)?;
    let mut files = Files::new();
    let mut top = names(root, 10)?;
    let _cache = if account == Some("client.uuid") && top.remove(".cache") {
        Some(pin(&root.join(".cache"))?)
    } else {
        None
    };
    ensure!(top.remove("world3d.bin"));
    let mut player = None;
    if let Some(account) = account {
        ensure!(top.remove(account));
        if !initial {
            ensure!(top.remove("world3d.bin.lock") && top.remove(&format!("{account}.lock")));
        }
        let identity = read(&root.join(account), 37)?;
        let id = if sandbox {
            identity
                .strip_suffix(b"\n")
                .context("Missing identity newline")?
        } else {
            identity.as_slice()
        };
        ensure!(uuid(id));
        let hex = std::str::from_utf8(id)?.replace('-', "");
        player = Some(u128::from_str_radix(&hex, 16)?.to_be_bytes());
        files.insert("1.uuid".into(), identity);
    }
    let data = read(&root.join("world3d.bin"), (1 << 20) - 1)?;
    let (key, regions) = manifest(&data, initial, sandbox)?;
    let main = format!("{key}.rkyv");
    let mut budget = (128 << 20) - data.len() as u64 - 36;
    for (ext, magic) in ARCHIVES {
        let name = format!("world3d.{ext}");
        ensure!(top.remove(&name));
        let dir = root.join(&name);
        let _pin = pin(&dir)?;
        let mut entries = names(&dir, 5)?;
        ensure!(entries.remove(&main));
        let bytes = archive(&dir.join(&main), magic, &mut budget)?;
        let body = &bytes[16..];
        match ext {
            "chunks" => {
                for (file, id) in index(body, key, regions.clone(), initial)? {
                    ensure!(entries.remove(&file));
                    let region = archive(&dir.join(&file), b"DNGCHK01", &mut budget)?;
                    ensure!(region[16..].windows(36).any(|w| w == id));
                    files.insert(format!("{name}/{file}"), region);
                }
            }
            "players" => {
                if sandbox {
                    for id in [91u8, 92] {
                        ensure!(
                            body.windows(16).filter(|w| *w == [id; 16]).count() == 1,
                            "Missing original flow player"
                        );
                    }
                }
                if let Some(player) = player {
                    ensure!(body.windows(16).filter(|w| *w == player).count() == 1);
                }
            }
            _ => ensure!(body.windows(36).any(|w| w == key.as_bytes())),
        }
        ensure!(entries.is_empty());
        files.insert(format!("{name}/{main}"), bytes);
    }
    ensure!(top.is_empty());
    files.insert("world3d.bin".into(), data);
    if sandbox {
        ensure!(files.len() == if initial { 10 } else { 11 });
    } else {
        ensure!(!initial || files.len() == 8);
    }
    Ok(files)
}

#[test]
fn sandbox_manifest_requires_the_flow_footprint_and_one_generation() -> Result<()> {
    let id = b"\xd9\x2411111111-1111-4111-8111-111111111111";
    let mut data = b"DNG3D001\xdc\x00\x10\x1d\x93\x00\xcc\x80\x00\xcd\x30\x39\x90\x90".to_vec();
    data.extend(id);
    data.push(0xc0);
    data.extend(id.repeat(2));
    data.extend([0xdc, 0, 70]);
    for x in -4i8..=5 {
        for z in -2i8..=4 {
            data.extend([0x92, x as u8, z as u8]);
        }
    }
    data.extend(id);
    data.extend(b"\xa7sandbox");
    data.extend([0, 0x92]);
    data.extend(id);
    data.extend([0x93, 0, 0, 0]);
    ensure!(manifest(&data, true, true)?.1.len() == 4);
    ensure!(manifest(&data, true, false).is_err());
    for (i, value) in [(63, b'2'), (142, 255), (141, 6), (389, b'S')] {
        let mut damaged = data.clone();
        damaged[i] = value;
        ensure!(manifest(&damaged, true, true).is_err());
    }
    Ok(())
}

#[test]
fn origin_generation_is_required_only_for_fresh_region() -> Result<()> {
    let key = "11111111-1111-4111-8111-111111111111";
    let mut body = key.as_bytes().repeat(2);
    body.extend([0; 8]);
    for n in [164_i32, -44, 0, 0, 12345, 0, 0, 0, 164, -112, -48, 1] {
        body.extend(n.to_le_bytes());
    }
    let keys = Keys::from([[0, 0]]);
    index(&body, key, keys.clone(), true)?;
    body[36] = b'2';
    ensure!(index(&body, key, keys.clone(), true).is_err());
    index(&body, key, keys.clone(), false)?;
    ensure!(index(&body, key, Keys::from([[0, 1]]), false).is_err());
    body[84] = 0;
    ensure!(index(&body, key, keys, false).is_err());
    Ok(())
}
