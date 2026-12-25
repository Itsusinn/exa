//! The launcher owns started. Derive originals from the run directory and compare files without writing to the source.
use anyhow::{ensure, Context, Result};
use std::{
    collections::BTreeSet,
    fs::{self, File},
    io::Read,
    path::Path,
};

pub(in crate::check) const ARCHIVES: [(&str, &[u8; 8]); 5] = [
    ("chunks", b"DNGREG01"),
    ("players", b"DNGPLY01"),
    ("entities", b"DNGENT01"),
    ("industry", b"DNGIND08"),
    ("frontier", b"DNGFRT01"),
];

fn lower(b: u8) -> bool {
    matches!(b, b'0'..=b'9' | b'a'..=b'f')
}

pub(in crate::check) fn uuid(bytes: &[u8]) -> bool {
    bytes.len() == 36
        && bytes.iter().enumerate().all(|(i, &b)| match i {
            8 | 13 | 18 | 23 => b == b'-',
            14 => b == b'4',
            19 => matches!(b, b'8' | b'9' | b'a' | b'b'),
            _ => lower(b),
        })
}

fn source_id(name: &str) -> Result<String> {
    let s = name
        .strip_prefix("r10-native-")
        .context("Run directory prefix mismatch")?;
    ensure!(s.len() == 32 && s.bytes().all(lower));
    let id = format!(
        "{}-{}-{}-{}-{}",
        &s[..8],
        &s[8..12],
        &s[12..16],
        &s[16..20],
        &s[20..]
    );
    ensure!(uuid(id.as_bytes()));
    Ok(id)
}

// Inspect open handles and retain directory handles through validation to prevent replacement.
pub(in crate::check) fn plain(path: &Path, dir: bool) -> Result<File> {
    open_plain(path, dir, false)
}

pub(in crate::check) fn open_plain(path: &Path, dir: bool, _writer_open: bool) -> Result<File> {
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
            options
                .share_mode(if _writer_open { 3 } else { 1 })
                .custom_flags(NO_FOLLOW);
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
pub(in crate::check) fn single(file: &File) -> Result<()> {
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
    // SAFETY: FileStandardInfo receives a live handle and a sufficiently large writable buffer.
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
pub(in crate::check) fn single(file: &File) -> Result<()> {
    use std::os::unix::fs::MetadataExt;
    ensure!(file.metadata()?.nlink() == 1);
    Ok(())
}

pub(in crate::check) fn read(path: &Path, limit: u64) -> Result<Vec<u8>> {
    let f = plain(path, false)?;
    single(&f)?;
    let n = f.metadata()?.len();
    ensure!(n <= limit);
    let mut data = Vec::new();
    f.take(n + 1).read_to_end(&mut data)?;
    ensure!(data.len() as u64 == n);
    Ok(data)
}

pub(in crate::check) fn names(path: &Path, max: usize) -> Result<BTreeSet<String>> {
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

#[derive(Clone, Copy)]
enum Phase {
    Spawn,
    Saved,
}

fn manifest_key(data: &[u8], phase: Phase) -> Result<&str> {
    let (xs, zs) = match phase {
        Phase::Spawn => (0_i8..=3, 0_i8..=3),
        Phase::Saved => (-2_i8..=4, -1_i8..=5),
    };
    let count = xs.len() * zs.len();
    let end = 140 + count * 3;
    ensure!(
        data.len() >= end + 47 + 43
            && data.starts_with(
                b"DNG3D001\xdc\x00\x10\x1d\x93\x00\xcc\x80\x00\xcd\x30\x39\x90\x90\xd9\x24"
            )
    );
    let key = generation(data)?;
    let reference = &data[22..60];
    let tail = &data[data.len() - 43..];
    ensure!(
        &reference[2..] == key.as_bytes()
            && data[60] == 0xc0
            && &data[61..99] == reference
            && &data[99..137] == reference
            && &data[end..end + 38] == reference
            && &data[end + 38..end + 47] == b"\xa8survival"
            && tail[0] == 0x92
            && &tail[1..39] == reference
            && tail[39] == 0x93
    );
    ensure!(
        data[137..140] == [0xdc, 0, count as u8],
        "Survival column count does not match stage"
    );
    // Unique columns and fixed counts imply one initial region and four across both axes after shutdown.
    let mut columns = BTreeSet::new();
    for &[tag, x, z] in data[140..end].as_chunks::<3>().0 {
        let pair = (x as i8, z as i8);
        ensure!(
            tag == 0x92 && xs.contains(&pair.0) && zs.contains(&pair.1) && columns.insert(pair),
            "Duplicate or out-of-bounds survival column"
        );
    }
    Ok(key)
}

// Fixed v29 rkyv index root. Saved regions may reuse older generations. The launcher verifies each reference.
fn index(body: &[u8], key: &str, phase: Phase) -> Result<()> {
    let (size, count) = match phase {
        Phase::Spawn => (128, 1_i32),
        Phase::Saved => (312, 4_i32),
    };
    ensure!(body.len() == size && body.starts_with(key.as_bytes()));
    let root = &body[size - 32..];
    ensure!(
        root[..8] == 12345_u64.to_le_bytes()
            && root[15] < 128
            && root[16..20] == [0xa4, 0, 0, 0]
            && root[20..24] == (16 - size as i32).to_le_bytes()
            && root[24..28] == (-24 * (count + 1)).to_le_bytes()
            && root[28..] == count.to_le_bytes()
    );
    if matches!(phase, Phase::Spawn) {
        ensure!(
            &body[36..72] == key.as_bytes()
                && body[72..80] == [0; 8]
                && body[80..84] == [0xa4, 0, 0, 0]
                && body[84..88] == (-44_i32).to_le_bytes()
                && u64::from_le_bytes(body[88..96].try_into()?)
                    <= u64::from_le_bytes(root[8..16].try_into()?)
        );
    }
    Ok(())
}

pub(in crate::check) fn saved(
    user: &Path,
    identity: &[u8],
    world: &File,
    client: &File,
) -> Result<Vec<u8>> {
    single(world)?;
    single(client)?;
    ensure!(read(&user.join("client.uuid"), 36)? == identity);
    let data = read(&user.join("world3d.bin"), (1 << 20) - 1)?;
    let key = manifest_key(&data, Phase::Saved)?;
    let chunks = user.join("world3d.chunks");
    let _pin = plain(&chunks, true)?;
    let bytes = read(&chunks.join(format!("{key}.rkyv")), 328)?;
    ensure!(bytes.starts_with(b"DNGREG01\x38\x01\x00\x00\x00\x00\x00\x00"));
    index(&bytes[16..], key, Phase::Saved)?;
    Ok(data)
}

pub(in crate::check) struct Initial {
    pub identity: Vec<u8>,
    pub manifest: Vec<u8>,
}

pub(in crate::check) fn verify(run: &Path) -> Result<Initial> {
    let id = source_id(
        run.file_name()
            .and_then(|s| s.to_str())
            .context("Missing run ID")?,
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
    let mut pins = vec![plain(&target, true)?];
    let mut root = target;
    for name in ["r6-d2-validation", "quic", &id] {
        root.push(name);
        pins.push(plain(&root, true)?);
    }
    compare(&root, run, &id)
}

fn compare(root: &Path, run: &Path, id: &str) -> Result<Initial> {
    let _run = plain(run, true)?;
    ensure!(names(run, 2)? == BTreeSet::from(["user".into(), "stdout.log".into()]));
    // Allow shared writes only on the launcher's existing log. Share saves for reading only.
    let log = open_plain(&run.join("stdout.log"), false, true)?;
    single(&log)?;
    let user = run.join("user");
    let _user = plain(&user, true)?;
    let mut src = names(root, 9)?;
    let mut dst = names(&user, 7)?;
    ensure!(src.remove("started") && src.remove("utility-bridge.txt"));
    ensure!(read(&root.join("started"), 0)?.is_empty());
    ensure!(read(&root.join("utility-bridge.txt"), 36)? == id.as_bytes());
    ensure!(src.remove("alice.uuid") && dst.remove("client.uuid"));
    ensure!(src.remove("world.bin") && dst.remove("world3d.bin"));
    let identity = read(&root.join("alice.uuid"), 36)?;
    ensure!(
        uuid(&identity) && identity == read(&user.join("client.uuid"), 36)?,
        "Identity mismatch"
    );
    let manifest = read(&root.join("world.bin"), (1 << 20) - 1)?;
    ensure!(
        manifest == read(&user.join("world3d.bin"), (1 << 20) - 1)?,
        "Manifest mismatch"
    );
    let key = manifest_key(&manifest, Phase::Spawn)?;
    let primary = format!("{key}.rkyv");
    let region = format!("r-0-0-{key}.rkyv");
    let mut budget = 128u64 << 20;
    for (ext, magic) in ARCHIVES {
        let (a, b) = (format!("world.{ext}"), format!("world3d.{ext}"));
        ensure!(src.remove(&a) && dst.remove(&b));
        let (a, b) = (root.join(a), user.join(b));
        let _pins = [plain(&a, true)?, plain(&b, true)?];
        let mut files = BTreeSet::from([primary.clone()]);
        if ext == "chunks" {
            files.insert(region.clone());
        }
        ensure!(names(&a, files.len())? == files && names(&b, files.len())? == files);
        for name in files {
            let header = if name == primary { magic } else { b"DNGCHK01" };
            let data = read(&a.join(&name), budget.min(32 << 20))?;
            ensure!(data.len() > 16 && data.starts_with(header));
            ensure!(u64::from_le_bytes(data[8..16].try_into()?) == (data.len() - 16) as u64);
            // Player archives contain only version and players. Bind the generation via manifest and filename.
            if ext == "chunks" && name == primary {
                index(&data[16..], key, Phase::Spawn)?;
            } else if ext == "players" {
                let hex = std::str::from_utf8(&identity)?.replace('-', "");
                let player = u128::from_str_radix(&hex, 16)?.to_be_bytes();
                ensure!(data[16..].windows(16).filter(|w| *w == player).count() == 1);
            } else {
                ensure!(data[16..].windows(36).any(|w| w == key.as_bytes()));
            }
            ensure!(
                data == read(&b.join(name), data.len() as u64)?,
                "Archive copy mismatch"
            );
            budget -= data.len() as u64;
        }
    }
    ensure!(src.is_empty() && dst.is_empty());
    Ok(Initial { identity, manifest })
}

#[cfg(test)]
mod tests {
    use super::*;
    fn sample(xs: std::ops::RangeInclusive<i8>, zs: std::ops::RangeInclusive<i8>) -> Vec<u8> {
        let mut data = b"DNG3D001\xdc\x00\x10\x1d\x93\x00\xcc\x80\x00\xcd\x30\x39\x90\x90".to_vec();
        let reference = b"\xd9\x2401234567-89ab-4def-8123-456789abcdef";
        data.extend(reference);
        data.push(0xc0);
        data.extend(reference.repeat(2));
        data.extend([0xdc, 0, (xs.len() * zs.len()) as u8]);
        for x in xs {
            for z in zs.clone() {
                data.extend([0x92, x as u8, z as u8]);
            }
        }
        data.extend(reference);
        data.extend(b"\xa8survival\x00\x92");
        data.extend(reference);
        data.extend([0x93, 0, 0, 0]);
        data
    }

    #[test]
    fn initial_spawn_columns() -> Result<()> {
        for (data, phase, wrong) in [
            (sample(0..=3, 0..=3), Phase::Spawn, Phase::Saved),
            (sample(-2..=4, -1..=5), Phase::Saved, Phase::Spawn),
        ] {
            manifest_key(&data, phase)?;
            assert!(manifest_key(&data, wrong).is_err());
            for end in 0..data.len() {
                assert!(manifest_key(&data[..end], phase).is_err());
            }
            let mut missing = data.clone();
            missing.drain(140..143);
            missing[139] -= 1;
            assert!(manifest_key(&missing, phase).is_err());
            let mut duplicate = data.clone();
            duplicate.copy_within(140..143, 143);
            assert!(manifest_key(&duplicate, phase).is_err());
            for pos in [24, 63, 101, 141, 142, data.len() - 40] {
                let mut bad = data.clone();
                bad[pos] = 9;
                assert!(manifest_key(&bad, phase).is_err());
            }
        }
        Ok(())
    }

    fn spawn_index(id: &str) -> Vec<u8> {
        let mut body = id.as_bytes().repeat(2);
        body.extend([0; 8]);
        body.extend(164_i32.to_le_bytes());
        body.extend((-44_i32).to_le_bytes());
        body.extend([0; 8]);
        body.extend(12345_u64.to_le_bytes());
        body.extend([0; 8]);
        for value in [164_i32, -112, -48, 1] {
            body.extend(value.to_le_bytes());
        }
        body
    }

    #[test]
    fn reject_wrong_region_generation_pointer_or_phase() -> Result<()> {
        let id = "01234567-89ab-4def-8123-456789abcdef";
        let body = spawn_index(id);
        index(&body, id, Phase::Spawn)?;
        assert!(index(&body, id, Phase::Saved).is_err());
        for pos in [0, 36, 72, 76, 80, 84, 88, 96, 112, 116, 120, 124] {
            let mut bad = body.clone();
            bad[pos] ^= 1;
            assert!(index(&bad, id, Phase::Spawn).is_err());
        }
        let mut saved = id.as_bytes().repeat(5);
        saved.resize(184, 0);
        for (x, z, ptr) in [
            (-1_i32, -1_i32, -156_i32),
            (-1, 0, -144),
            (0, -1, -132),
            (0, 0, -120),
        ] {
            for value in [x, z, 164, ptr, 0, 0] {
                saved.extend(value.to_le_bytes());
            }
        }
        saved.extend(12345_u64.to_le_bytes());
        saved.extend([0; 8]);
        for value in [164_i32, -296, -120, 4] {
            saved.extend(value.to_le_bytes());
        }
        index(&saved, id, Phase::Saved)?;
        assert!(index(&saved, id, Phase::Spawn).is_err());

        let user = super::super::tests::isolated()?;
        let world = File::create(user.join("world3d.bin.lock"))?;
        let client = File::create(user.join("client.uuid.lock"))?;
        world.try_lock()?;
        client.try_lock()?;
        fs::write(user.join("client.uuid"), id)?;
        let chunks = user.join("world3d.chunks");
        fs::create_dir(&chunks)?;
        let path = chunks.join(format!("{id}.rkyv"));
        let manifest = user.join("world3d.bin");
        let verify = || super::saved(&user, id.as_bytes(), &world, &client);
        let data = sample(-2..=4, -1..=5);
        fs::write(&manifest, &data)?;
        fs::write(
            &path,
            [b"DNGREG01".as_slice(), &128_u64.to_le_bytes(), &body].concat(),
        )?;
        assert!(verify().is_err());
        fs::write(
            &path,
            [b"DNGREG01".as_slice(), &312_u64.to_le_bytes(), &saved].concat(),
        )?;
        assert_eq!(verify()?, data);
        fs::write(&manifest, sample(0..=3, 0..=3))?;
        assert!(verify().is_err());
        Ok(())
    }

    #[test]
    fn reject_extra_files_links_truncation_and_changed_copies() -> Result<()> {
        let base = super::super::tests::isolated()?;
        let root = base.join("source");
        let run = base.join("run");
        let user = run.join("user");
        fs::create_dir(&root)?;
        fs::create_dir(&run)?;
        fs::create_dir(&user)?;
        let id = "01234567-89ab-4def-8123-456789abcdef";
        let identity = "01234567-89ab-4def-8123-456789abcdee";
        fs::write(root.join("started"), [])?;
        fs::write(root.join("utility-bridge.txt"), id)?;
        fs::write(root.join("alice.uuid"), identity)?;
        fs::write(user.join("client.uuid"), identity)?;
        let data = sample(0..=3, 0..=3);
        fs::write(root.join("world.bin"), &data)?;
        fs::write(user.join("world3d.bin"), &data)?;
        let player = u128::from_str_radix(&identity.replace('-', ""), 16)?.to_be_bytes();
        for (ext, magic) in ARCHIVES {
            let a = root.join(format!("world.{ext}"));
            let b = user.join(format!("world3d.{ext}"));
            for dir in [a, b] {
                fs::create_dir(&dir)?;
                let index = spawn_index(id);
                let body = if ext == "chunks" {
                    index.as_slice()
                } else if ext == "players" {
                    player.as_slice()
                } else {
                    id.as_bytes()
                };
                let mut bytes =
                    [magic.as_slice(), &(body.len() as u64).to_le_bytes(), body].concat();
                fs::write(dir.join(format!("{id}.rkyv")), &bytes)?;
                if ext == "chunks" {
                    bytes[..8].copy_from_slice(b"DNGCHK01");
                    fs::write(dir.join(format!("r-0-0-{id}.rkyv")), &bytes)?;
                }
            }
        }
        // replay_pair opens the log before child creation and holds its writer until game exit.
        let log = run.join("stdout.log");
        let writer = File::create_new(&log)?;
        compare(&root, &run, id)?;
        drop(writer);
        fs::remove_file(&log)?;
        ensure!(compare(&root, &run, id).is_err());
        fs::create_dir(&log)?;
        ensure!(compare(&root, &run, id).is_err());
        fs::remove_dir(&log)?;
        let other = base.join("other.log");
        fs::write(&other, [])?;
        fs::hard_link(other, &log)?;
        ensure!(compare(&root, &run, id).is_err());
        fs::remove_file(&log)?;
        let _writer = File::create_new(&log)?;
        let extra = run.join("exit.txt");
        fs::write(&extra, [])?;
        ensure!(compare(&root, &run, id).is_err());
        fs::remove_file(extra)?;
        let dirs = [root.join("world.chunks"), user.join("world3d.chunks")];
        for dir in &dirs {
            fs::write(dir.join(format!("r-0--1-{id}.rkyv")), [])?;
        }
        ensure!(compare(&root, &run, id).is_err());
        for dir in &dirs {
            fs::remove_file(dir.join(format!("r-0--1-{id}.rkyv")))?;
            fs::rename(
                dir.join(format!("r-0-0-{id}.rkyv")),
                dir.join(format!("r-0-0-{identity}.rkyv")),
            )?;
        }
        ensure!(compare(&root, &run, id).is_err());
        for dir in &dirs {
            fs::rename(
                dir.join(format!("r-0-0-{identity}.rkyv")),
                dir.join(format!("r-0-0-{id}.rkyv")),
            )?;
        }
        compare(&root, &run, id)?;
        let paths = [root.join("world.players"), user.join("world3d.players")]
            .map(|d| d.join(format!("{id}.rkyv")));
        let original = fs::read(&paths[0])?;
        for body in [vec![0; 16], player.repeat(2)] {
            let bad = [&original[..8], &(body.len() as u64).to_le_bytes(), &body].concat();
            for path in &paths {
                fs::write(path, &bad)?;
            }
            ensure!(compare(&root, &run, id).is_err());
        }
        for path in &paths {
            fs::write(path, &original)?;
            fs::rename(path, path.with_file_name(format!("{identity}.rkyv")))?;
        }
        ensure!(compare(&root, &run, id).is_err());
        for path in &paths {
            fs::rename(path.with_file_name(format!("{identity}.rkyv")), path)?;
        }
        compare(&root, &run, id)?;
        let copy = user.join("client.uuid");
        fs::write(&copy, id)?;
        ensure!(compare(&root, &run, id).is_err());
        fs::write(&copy, identity)?;
        fs::write(user.join("world3d.bin"), &data[..139])?;
        ensure!(compare(&root, &run, id).is_err());
        fs::write(user.join("world3d.bin"), data)?;
        compare(&root, &run, id)?;
        fs::hard_link(&copy, base.join("alias"))?;
        ensure!(compare(&root, &run, id).is_err());
        fs::write(root.join("world.bin.lock"), [])?;
        ensure!(names(&root, 9).is_err());
        Ok(())
    }

    #[test]
    fn only_canonical_fresh_v4_names() {
        let name = "r10-native-0123456789ab4def8123456789abcdef";
        assert_eq!(
            source_id(name).unwrap(),
            "01234567-89ab-4def-8123-456789abcdef"
        );
        for bad in [
            name.to_uppercase(),
            name.replace("4def", "5def"),
            name.replace("8123", "7123"),
            format!("{name}/.."),
            name.replace("ab", "é"),
        ] {
            assert!(source_id(&bad).is_err());
        }
    }
}
