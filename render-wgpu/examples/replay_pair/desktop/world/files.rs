use super::*;
use std::os::windows::fs::OpenOptionsExt;

const ARCHIVES: [(&str, &[u8; 8]); 5] = [
    ("world3d.chunks", b"DNGREG01"),
    ("world3d.players", b"DNGPLY01"),
    ("world3d.entities", b"DNGENT01"),
    ("world3d.industry", b"DNGIND08"),
    ("world3d.frontier", b"DNGFRT01"),
];

pub(super) fn inventory(dir: &Path) -> Result<()> {
    for p in dir.ancestors() {
        local(p)?;
    }
    for item in fs::read_dir(dir)? {
        let item = item?;
        local(&item.path())?;
        let ty = item.file_type()?;
        match item.file_name().to_str() {
            Some("out" | "user") if ty.is_dir() => {}
            Some("stdout.log" | "exit.txt" | "native-world.json") if ty.is_file() => {}
            _ => anyhow::bail!("运行目录出现意外项"),
        }
    }
    ensure!(read(&dir.join("exit.txt"), 8)? == b"0\n");
    let out = dir.join("out");
    local(&out)?;
    let mut expected = SHOTS
        .map(String::from)
        .into_iter()
        .collect::<std::collections::BTreeSet<_>>();
    expected.extend(["events.jsonl".to_owned(), "result.json".to_owned()]);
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
    ensure!(expected.is_empty(), "缺少运行证据");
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

// 只允许隔离 HOME 下的 AMD 驱动缓存和存档。先查每一级，再进入目录。
fn user_tree(dir: &Path, level: usize, left: &mut usize) -> Result<()> {
    local(dir)?;
    for item in fs::read_dir(dir)? {
        *left = left.checked_sub(1).context("隔离文件过多")?;
        let item = item?;
        let path = item.path();
        local(&path)?;
        let name = item.file_name();
        let name = name.to_str().context("文件名异常")?;
        if item.file_type()?.is_dir() {
            match (level, name) {
                (0, ".cache") | (1, "AMD") | (2, "DxcCache" | "VkCache") => {
                    user_tree(&path, level + 1, left)?;
                }
                (0, n) if ARCHIVES.iter().any(|(a, _)| *a == n) => user_tree(&path, 4, left)?,
                _ => anyhow::bail!("意外用户子目录"),
            }
        } else {
            ensure!(item.file_type()?.is_file());
            match (level, name) {
                (0, "client.uuid" | "world3d.bin" | "client.uuid.lock" | "world3d.bin.lock") => {}
                (3, n)
                    if n.strip_suffix(".parc").is_some_and(|s| {
                        !s.is_empty() && s.bytes().all(|c| c.is_ascii_hexdigit() || c == b'.')
                    }) => {}
                (4, n) if n.ends_with(".rkyv") && item.metadata()?.len() > 16 => {}
                _ => anyhow::bail!("意外用户文件"),
            }
        }
    }
    Ok(())
}

fn lock(path: &Path) -> Result<File> {
    local(path)?;
    let file = File::options().read(true).share_mode(0).open(path)?;
    ensure!(file.metadata()?.len() == 0);
    file.try_lock().context("退出后锁仍被占用")?;
    Ok(file)
}

// 清单为 MessagePack。仅提取固定长度、重复五次的归档批次，绝不按清单拼接路径。
fn generation(manifest: &[u8]) -> Result<&[u8]> {
    ensure!(
        manifest.starts_with(b"DNG3D001\xdc\x00\x10\x1d"),
        "世界头或版本异常"
    );
    let mut ids = manifest
        .windows(38)
        .filter(|w| w.starts_with(b"\xd9\x24") && uuid(&w[2..]));
    let first = ids.next().context("缺少归档批次")?;
    ensure!(ids.filter(|id| *id == first).count() == 4, "归档批次不一致");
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
    user_tree(user, 0, &mut 16384)?;
    let _world = lock(&user.join("world3d.bin.lock"))?;
    let _client = lock(&user.join("client.uuid.lock"))?;
    let identity = read(&user.join("client.uuid"), 37)?;
    ensure!(
        identity.strip_suffix(b"\n").is_some_and(uuid),
        "身份格式不符"
    );
    let manifest = read(&user.join("world3d.bin"), (1 << 20) - 1)?;
    let id = generation(&manifest)?;
    for (dir, magic) in ARCHIVES {
        let mut found = false;
        for item in fs::read_dir(user.join(dir))? {
            let item = item?;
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
                ensure!(!found && &header == magic, "归档头不符");
                found = true;
            }
        }
        ensure!(found, "缺少对应归档 {dir}");
    }
    Ok(
        json!({"version":29, "manifest_bytes":manifest.len(),"archive_headers":5,
        "uuid_v4":true,"locks_released":true,"independent_decode":false}),
    )
}
