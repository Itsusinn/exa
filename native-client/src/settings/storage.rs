use super::{config::Document, invalid, Features, Settings};
use std::{
    fs::{self, File},
    io::{self, Write},
    path::{Path, PathBuf},
    sync::atomic::{AtomicU64, Ordering},
};

/// 持有原始文本以保留未知设置。打开失败时请展示错误，不要用默认设置覆盖原件。
#[derive(Debug)]
pub struct SettingsFile {
    pub values: Settings,
    path: PathBuf,
    original: Option<String>,
    v7: bool,
}

impl SettingsFile {
    pub fn open(path: &Path, features: &Features) -> io::Result<Self> {
        let original = read(path).map_err(|e| context("读取", path, e))?;
        let values = Document::parse(original.as_deref().unwrap_or_default())
            .and_then(|doc| doc.settings())
            .map_err(|e| context("解析", path, e))?;
        Ok(Self {
            values,
            path: path.into(),
            original,
            v7: features.v7,
        })
    }

    /// 成功写入返回 true，内容相同时不触碰文件。关闭 V7 时保留原世界音量字段。
    pub fn save(&mut self) -> io::Result<bool> {
        let doc = Document::parse(self.original.as_deref().unwrap_or_default())?;
        let next = doc.encode(&self.values, self.v7);
        if self.original.as_ref() == Some(&next) {
            return Ok(false);
        }
        self.publish(&next)
            .map_err(|e| context("保存", &self.path, e))?;
        self.original = Some(next);
        Ok(true)
    }

    fn publish(&self, next: &str) -> io::Result<()> {
        static SERIAL: AtomicU64 = AtomicU64::new(0);
        let dir = self
            .path
            .parent()
            .ok_or_else(|| invalid("缺少设置文件名"))?;
        fs::create_dir_all(dir)?;
        let temp = dir.join(format!(
            ".settings-{}-{}.tmp",
            std::process::id(),
            SERIAL.fetch_add(1, Ordering::Relaxed)
        ));
        let mut file = File::create_new(&temp)?;
        let result = (|| {
            file.write_all(next.as_bytes())?;
            file.sync_all()?;
            drop(file);
            if read(&self.path)? != self.original {
                return Err(invalid("文件已在别处修改，请重新打开设置"));
            }
            fs::rename(&temp, &self.path)
        })();
        if result.is_err() {
            let _ = fs::remove_file(temp);
        }
        result
    }
}

fn read(path: &Path) -> io::Result<Option<String>> {
    match fs::symlink_metadata(path) {
        Err(e) if e.kind() == io::ErrorKind::NotFound => Ok(None),
        Err(e) => Err(e),
        Ok(m) if m.is_file() => fs::read_to_string(path).map(Some),
        Ok(_) => Err(invalid("设置路径必须是普通文件")),
    }
}

fn context(action: &str, path: &Path, error: io::Error) -> io::Error {
    io::Error::new(
        error.kind(),
        format!("{action}设置失败（{}）：{error}", path.display()),
    )
}
