//! 启动器拥有 started。这里仅从本轮目录名反推原件，逐文件核对，不写源目录。
use anyhow::{ensure, Context, Result};
use std::{
    collections::BTreeSet,
    fs::{self, File},
    io::Read,
    path::Path,
};

const ARCHIVES: [(&str, &[u8; 8]); 5] = [
    ("chunks", b"DNGREG01"),
    ("players", b"DNGPLY01"),
    ("entities", b"DNGENT01"),
    ("industry", b"DNGIND08"),
    ("frontier", b"DNGFRT01"),
];

fn lower(b: u8) -> bool {
    matches!(b, b'0'..=b'9' | b'a'..=b'f')
}

fn uuid(bytes: &[u8]) -> bool {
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
        .context("运行目录前缀不符")?;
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

// 核对打开后的句柄。检查目录期间保留句柄，避免文件名核验后目录被替换。
fn plain(path: &Path, dir: bool) -> Result<File> {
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
fn single(file: &File) -> Result<()> {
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
    // SAFETY: FileStandardInfo 使用持有中的文件句柄和足尺寸的可写缓冲区。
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
fn single(file: &File) -> Result<()> {
    use std::os::unix::fs::MetadataExt;
    ensure!(file.metadata()?.nlink() == 1);
    Ok(())
}

fn read(path: &Path, limit: u64) -> Result<Vec<u8>> {
    let f = plain(path, false)?;
    single(&f)?;
    let n = f.metadata()?.len();
    ensure!(n <= limit);
    let mut data = Vec::new();
    f.take(n + 1).read_to_end(&mut data)?;
    ensure!(data.len() as u64 == n);
    Ok(data)
}

fn names(path: &Path, max: usize) -> Result<BTreeSet<String>> {
    let _pin = plain(path, true)?;
    let mut names = BTreeSet::new();
    for entry in fs::read_dir(path)? {
        let name = entry?
            .file_name()
            .into_string()
            .map_err(|_| anyhow::anyhow!("文件名无效"))?;
        ensure!(names.len() < max && name.is_ascii() && name.len() < 96 && names.insert(name));
    }
    Ok(names)
}

fn generation(data: &[u8]) -> Result<&str> {
    ensure!(data.starts_with(b"DNG3D001\xdc\x00\x10\x1d"));
    let mut ids = data
        .windows(38)
        .filter(|s| s.starts_with(b"\xd9\x24") && uuid(&s[2..]));
    let first = ids.next().context("缺少归档批次")?;
    ensure!(ids.by_ref().take(4).filter(|s| *s == first).count() == 4 && ids.next().is_none());
    Ok(std::str::from_utf8(&first[2..])?)
}

fn regions(data: &[u8]) -> Result<BTreeSet<String>> {
    ensure!(
        data.len() >= 140
            && data.starts_with(
                b"DNG3D001\xdc\x00\x10\x1d\x93\x00\xcc\x80\x00\xcd\x30\x39\x90\x90\xd9\x24"
            )
    );
    let (start, n) = match data[137] {
        b @ 0x91..=0x9f => (138, usize::from(b - 0x90)),
        0xdc => (140, usize::from(u16::from_be_bytes([data[138], data[139]]))),
        _ => anyhow::bail!("初始列清单不符"),
    };
    let end = start + 3 * n;
    ensure!(
        (1..=1024).contains(&n) && data.get(end + 38..end + 47) == Some(b"\xa8survival".as_slice())
    );
    let mut result = BTreeSet::new();
    let mut columns = BTreeSet::new();
    for &[tag, x, z] in data[start..end].as_chunks::<3>().0 {
        let (x, z) = (x as i8, z as i8);
        ensure!(
            tag == 0x92
                && columns.insert((x, z))
                && (-16..16).contains(&x)
                && (-16..16).contains(&z)
        );
        result.insert(format!("{}-{}", x.div_euclid(16), z.div_euclid(16)));
    }
    ensure!(
        result == BTreeSet::from(["-1--1", "-1-0", "0--1", "0-0"].map(String::from)),
        "供水站初始档必须包含四个区域"
    );
    Ok(result)
}

pub(in crate::check) struct Initial {
    pub identity: Vec<u8>,
    pub manifest: Vec<u8>,
}

pub(in crate::check) fn verify(run: &Path) -> Result<Initial> {
    let id = source_id(
        run.file_name()
            .and_then(|s| s.to_str())
            .context("缺少运行标识")?,
    )?;
    let target = Path::new(env!("CARGO_MANIFEST_DIR"))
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
    ensure!(names(run, 1)? == BTreeSet::from(["user".into()]));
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
        "身份不符"
    );
    let manifest = read(&root.join("world.bin"), (1 << 20) - 1)?;
    ensure!(
        manifest == read(&user.join("world3d.bin"), (1 << 20) - 1)?,
        "清单不符"
    );
    let key = generation(&manifest)?;
    let primary = format!("{key}.rkyv");
    let expected = regions(&manifest)?;
    let mut budget = 128u64 << 20;
    for (ext, magic) in ARCHIVES {
        let (a, b) = (format!("world.{ext}"), format!("world3d.{ext}"));
        ensure!(src.remove(&a) && dst.remove(&b));
        let (a, b) = (root.join(a), user.join(b));
        let _pins = [plain(&a, true)?, plain(&b, true)?];
        let files = names(&a, 5)?;
        ensure!(files == names(&b, 5)? && files.contains(&primary));
        let mut regions = BTreeSet::new();
        for name in files {
            let header = if name == primary {
                magic
            } else {
                ensure!(ext == "chunks");
                let region = expected
                    .iter()
                    .find(|r| name == format!("r-{r}-{key}.rkyv"))
                    .context("意外区域")?;
                ensure!(regions.insert(region));
                b"DNGCHK01"
            };
            let data = read(&a.join(&name), budget.min(32 << 20))?;
            ensure!(data.len() > 16 && data.starts_with(header));
            ensure!(u64::from_le_bytes(data[8..16].try_into()?) == (data.len() - 16) as u64);
            // 玩家归档只存版本和玩家。批次由清单与文件名绑定。
            if ext == "players" {
                let hex = std::str::from_utf8(&identity)?.replace('-', "");
                let player = u128::from_str_radix(&hex, 16)?.to_be_bytes();
                ensure!(data[16..].windows(16).filter(|w| *w == player).count() == 1);
            } else {
                ensure!(data[16..].windows(36).any(|w| w == key.as_bytes()));
            }
            ensure!(
                data == read(&b.join(name), data.len() as u64)?,
                "归档副本不符"
            );
            budget -= data.len() as u64;
        }
        ensure!(regions.len() == if ext == "chunks" { expected.len() } else { 0 });
    }
    ensure!(src.is_empty() && dst.is_empty());
    Ok(Initial { identity, manifest })
}

#[cfg(test)]
mod tests {
    use super::*;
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
        let mut data = b"DNG3D001\xdc\x00\x10\x1d\x93\x00\xcc\x80\x00\xcd\x30\x39\x90\x90".to_vec();
        let reference = [b"\xd9\x24".as_slice(), id.as_bytes()].concat();
        data.extend(&reference);
        data.push(0xc0);
        data.extend(reference.repeat(2));
        data.extend([0x94, 0x92, 0, 0, 0x92, 255, 0, 0x92, 0, 255, 0x92, 255, 255]);
        data.extend(&reference);
        data.extend(b"\xa8survival");
        data.extend(&reference);
        let mut missing = data.clone();
        missing[148] = 1;
        ensure!(regions(&missing).is_err());
        let mut extra = data.clone();
        extra[137] = 0x95;
        extra.splice(150..150, [0x92, 16, 0]);
        ensure!(regions(&extra).is_err());
        fs::write(root.join("world.bin"), &data)?;
        fs::write(user.join("world3d.bin"), &data)?;
        let player = u128::from_str_radix(&identity.replace('-', ""), 16)?.to_be_bytes();
        for (ext, magic) in ARCHIVES {
            let a = root.join(format!("world.{ext}"));
            let b = user.join(format!("world3d.{ext}"));
            for dir in [a, b] {
                fs::create_dir(&dir)?;
                let body = if ext == "players" {
                    player.as_slice()
                } else {
                    id.as_bytes()
                };
                let mut bytes =
                    [magic.as_slice(), &(body.len() as u64).to_le_bytes(), body].concat();
                fs::write(dir.join(format!("{id}.rkyv")), &bytes)?;
                if ext == "chunks" {
                    bytes[..8].copy_from_slice(b"DNGCHK01");
                    for r in ["-1--1", "-1-0", "0--1", "0-0"] {
                        fs::write(dir.join(format!("r-{r}-{id}.rkyv")), &bytes)?;
                    }
                }
            }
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
