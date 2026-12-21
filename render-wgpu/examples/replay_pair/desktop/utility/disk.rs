//! 停服后重新枚举本轮白名单并独占两把文件锁，复核时重算全部存档摘要。
use super::*;
use archive::Phase;
use fixture::{directory, exact, pin, read, single, Origin};
use std::{
    collections::{BTreeMap, BTreeSet},
    fs::{self, File},
    os::windows::fs::OpenOptionsExt,
};

pub(in super::super) fn lock(path: &Path) -> Result<File> {
    let file = File::options()
        .read(true)
        .share_mode(0)
        .custom_flags(0x0020_0000)
        .open(path)?;
    ensure!(single(&file)? == 0);
    file.try_lock().context("退出后锁仍被占用")?;
    Ok(file)
}

pub(in super::super) fn cache(path: &Path, depth: usize, left: &mut usize) -> Result<()> {
    let _pin = directory(path)?;
    for entry in fs::read_dir(path)? {
        *left = left.checked_sub(1).context("缓存目录项过多")?;
        let entry = entry?;
        let name = entry.file_name();
        let name = name.to_str().context("缓存名异常")?;
        match (depth, name) {
            (0, "AMD") | (1, "DxcCache" | "VkCache") => cache(&entry.path(), depth + 1, left)?,
            (2, n)
                if n.strip_suffix(".parc").is_some_and(|s| {
                    !s.is_empty() && s.bytes().all(|b| b.is_ascii_hexdigit() || b == b'.')
                }) =>
            {
                let file = File::options()
                    .read(true)
                    .custom_flags(0x0020_0000)
                    .open(entry.path())?;
                single(&file)?;
            }
            _ => anyhow::bail!("意外驱动缓存"),
        }
    }
    Ok(())
}

// v29 的单区或四区 DNGREG01 索引。rkyv 32 位相对指针，只读固定宽度的键和世代。
// 区域可沿用旧代，必须逐一匹配对应的索引项，不能用任意同名后缀代替。
fn offset(body: &[u8], at: usize) -> Result<usize> {
    let ptr = i32::from_le_bytes(body[at..at + 4].try_into()?);
    at.checked_add_signed(ptr as isize).context("索引指针越界")
}

// ChunkArchive 的世代是首个变长字段。核对根指针，避免把别处的同名字符串当成世代。
pub(in super::super) fn chunk(body: &[u8], generation: &str) -> Result<()> {
    ensure!(body.len() >= 36 + 48);
    let root = body.len() - 48;
    ensure!(body[root..root + 4] == 3_u32.to_le_bytes());
    ensure!(body[root + 16..root + 24] == 12345_u64.to_le_bytes());
    ensure!(body[root + 24..root + 28] == [0xa4, 0, 0, 0]);
    ensure!(offset(body, root + 28)? == 4);
    ensure!(
        archive::canonical(&body[..36])? == generation,
        "区域世代不匹配"
    );
    Ok(())
}

pub(in super::super) fn regions<'a>(
    body: &'a [u8],
    generation: &str,
    phase: Phase,
) -> Result<BTreeMap<String, &'a str>> {
    let keys = phase.keys();
    let len = match phase {
        Phase::Initial => 128,
        Phase::Saved => 312,
    };
    ensure!(body.len() == len, "区域索引与存档阶段不符");
    let root = body.len().checked_sub(32).context("区域索引截断")?;
    ensure!(body[root..root + 8] == 12345_u64.to_le_bytes());
    let vector = root + 24;
    ensure!(body[vector + 4..] == (keys.len() as u32).to_le_bytes());
    let start = offset(body, vector)?;
    ensure!(start.checked_add(keys.len() * 24) == Some(root));
    let tick = u64::from_le_bytes(body[root + 8..root + 16].try_into()?);
    ensure!(tick <= i64::MAX as u64);
    let uuid_at = |pos: usize, expected: usize| -> Result<&str> {
        ensure!(body[pos..pos + 4] == [0xa4, 0, 0, 0], "世代字段长度不符");
        let pointer = offset(body, pos + 4)?
            .checked_sub(4)
            .context("世代指针越界")?;
        ensure!(pointer == expected && pointer + 36 <= start);
        archive::canonical(&body[pointer..pointer + 36])
    };
    ensure!(uuid_at(root + 16, 0)? == generation, "索引主世代不一致");
    let mut files = BTreeMap::new();
    for (i, [x, z]) in keys.iter().enumerate() {
        let pos = start + i * 24;
        ensure!(
            body[pos..pos + 4] == x.to_le_bytes() && body[pos + 4..pos + 8] == z.to_le_bytes(),
            "区域索引不完整"
        );
        let id = uuid_at(pos + 8, 36 * (i + 1))?;
        ensure!(
            phase == Phase::Saved || id == generation,
            "初始区域世代不符"
        );
        ensure!(u64::from_le_bytes(body[pos + 16..pos + 24].try_into()?) <= tick);
        files.insert(format!("r-{x}-{z}-{id}.rkyv"), id);
    }
    Ok(files)
}

pub(super) fn verify(dir: &Path, origin: &Origin) -> Result<Value> {
    let _run = pin(dir)?;
    let mut root = BTreeSet::from(["user", "out", "stdout.log", "exit.txt"].map(String::from));
    if dir.join("native-utility.json").try_exists()? {
        root.insert("native-utility.json".into());
        read(&dir.join("native-utility.json"), 1 << 20)?;
    }
    exact(dir, root)?;
    ensure!(read(&dir.join("exit.txt"), 8)? == b"0\n");
    let out = dir.join("out");
    let _out = directory(&out)?;
    exact(
        &out,
        SHOTS
            .into_iter()
            .chain(["result.json", "events.jsonl"])
            .map(String::from)
            .collect(),
    )?;
    let user = dir.join("user");
    let _user = directory(&user)?;
    let mut names = BTreeSet::from(
        [
            "client.uuid",
            "world3d.bin",
            "world3d.bin.lock",
            "client.uuid.lock",
        ]
        .map(String::from),
    );
    names.extend(archive::KINDS.map(|(name, _)| format!("world3d.{name}")));
    if user.join(".cache").try_exists()? {
        cache(&user.join(".cache"), 0, &mut 16384)?;
        names.insert(".cache".into());
    }
    exact(&user, names)?;
    let _world = lock(&user.join("world3d.bin.lock"))?;
    let _client = lock(&user.join("client.uuid.lock"))?;
    let mut disk = origin.verify(dir)?;
    disk["locks_released"] = json!(true);
    Ok(disk)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn wrong_generation_truncation_and_cross_region_rejected() -> Result<()> {
        let id = "01234567-89ab-4cde-8abc-0123456789ab";
        let old = "11234567-89ab-4cde-8abc-0123456789ab";
        let mut payload = id.as_bytes().repeat(5);
        payload[36..72].copy_from_slice(old.as_bytes());
        payload.resize(184, 0);
        let string = |data: &mut Vec<u8>, p: usize| {
            let offset = p as i32 - data.len() as i32;
            data.extend([0xa4, 0, 0, 0]);
            data.extend(offset.to_le_bytes());
        };
        for (i, [x, z]) in [[-1_i32, -1_i32], [-1, 0], [0, -1], [0, 0]]
            .into_iter()
            .enumerate()
        {
            payload.extend(x.to_le_bytes());
            payload.extend(z.to_le_bytes());
            string(&mut payload, 36 * (i + 1));
            payload.extend(7_u64.to_le_bytes());
        }
        payload.extend(12345_u64.to_le_bytes());
        payload.extend(8_u64.to_le_bytes());
        string(&mut payload, 0);
        payload.extend((-120_i32).to_le_bytes());
        payload.extend(4_u32.to_le_bytes());
        let mut part = old.as_bytes().to_vec();
        part.extend(id.as_bytes());
        part.extend(3_u32.to_le_bytes());
        part.extend([0; 12]);
        part.extend(12345_u64.to_le_bytes());
        string(&mut part, 0);
        part.extend([0; 16]);
        chunk(&part, old)?;
        assert!(chunk(&part, id).is_err());
        part[100] ^= 1;
        assert!(chunk(&part, old).is_err());

        let mut initial = id.as_bytes().repeat(2);
        initial.extend([0; 8]);
        string(&mut initial, 36);
        initial.extend(7_u64.to_le_bytes());
        initial.extend(12345_u64.to_le_bytes());
        initial.extend(8_u64.to_le_bytes());
        string(&mut initial, 0);
        initial.extend((-48_i32).to_le_bytes());
        initial.extend(1_u32.to_le_bytes());
        let origin = regions(&initial, id, Phase::Initial)?;
        assert_eq!(origin[&format!("r-0-0-{id}.rkyv")], id);
        assert!(regions(&initial, id, Phase::Saved).is_err());
        assert!(regions(&payload, id, Phase::Initial).is_err());
        for i in [0, 36, 72, 76, 84, 112, 120, 124] {
            let mut wrong = initial.clone();
            wrong[i] ^= 1;
            assert!(regions(&wrong, id, Phase::Initial).is_err(), "偏移 {i}");
        }
        let mut missing = payload.clone();
        missing[308] = 3;
        assert!(regions(&missing, id, Phase::Saved).is_err());
        missing[308] = 4;
        missing.copy_within(184..192, 208);
        assert!(regions(&missing, id, Phase::Saved).is_err());
        let names = regions(&payload, id, Phase::Saved)?;
        assert_eq!(names[&format!("r--1--1-{old}.rkyv")], old);
        assert!(!names.contains_key(&format!("r--1--1-{id}.rkyv")));
        assert!(regions(&payload, old, Phase::Saved).is_err());
        for len in 0..payload.len() {
            assert!(regions(&payload[..len], id, Phase::Saved).is_err());
        }
        for i in [0, 36 + 14, 184, 192, 196, 207, 280, 300, 304, 308] {
            let mut wrong = payload.clone();
            wrong[i] ^= 1;
            assert!(regions(&wrong, id, Phase::Saved).is_err(), "偏移 {i}");
        }
        Ok(())
    }

    #[test]
    fn both_locks_must_be_empty_and_available() -> Result<()> {
        let target = Path::new(env!("CARGO_MANIFEST_DIR"))
            .parent()
            .unwrap()
            .join("target");
        let _pin = pin(&target)?;
        let root = target.join(format!(
            "m8i3b-locks-{}",
            super::super::super::native::random_name()?
        ));
        fs::create_dir(&root)?;
        let _root = directory(&root)?;
        for name in ["client.uuid.lock", "world3d.bin.lock"] {
            let path = root.join(name);
            let file = File::create_new(&path)?;
            file.try_lock()?;
            assert!(lock(&path).is_err());
            drop(file);
            drop(lock(&path)?);
            fs::write(&path, [1])?;
            assert!(lock(&path).is_err());
        }
        Ok(())
    }
}
