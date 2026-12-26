use super::{config::Document, invalid, Settings};
use std::{
    fs::{self, File},
    io::{self, Write},
    path::{Path, PathBuf},
    sync::atomic::{AtomicU64, Ordering},
};

/// Keep original text for unknown settings. Surface open failures without overwriting originals with defaults.
#[derive(Clone, Debug)]
pub struct SettingsFile {
    pub values: Settings,
    path: PathBuf,
    original: Option<String>,
}

impl SettingsFile {
    pub fn open(path: &Path) -> io::Result<Self> {
        let original = read(path).map_err(|e| context("read", path, e))?;
        let values = Document::parse(original.as_deref().unwrap_or_default())
            .and_then(|doc| doc.settings())
            .map_err(|e| context("parse", path, e))?;
        Ok(Self {
            values,
            path: path.into(),
            original,
        })
    }

    /// Return true after a write. Leave identical files untouched.
    pub fn save(&mut self) -> io::Result<bool> {
        let doc = Document::parse(self.original.as_deref().unwrap_or_default())?;
        self.commit(doc.encode(&self.values))
    }

    /// Automatic writes must not persist launch overrides or alter unrelated legacy settings.
    pub fn save_tutorial_completion(&mut self) -> io::Result<bool> {
        self.values.survival_tutorial_complete = true;
        let doc = Document::parse(self.original.as_deref().unwrap_or_default())?;
        self.commit(doc.complete_tutorial())
    }

    fn commit(&mut self, next: String) -> io::Result<bool> {
        if self.original.as_ref() == Some(&next) {
            return Ok(false);
        }
        self.publish(&next).map_err(|error| {
            io::Error::new(
                error.kind(),
                SaveFailure {
                    path: self.path.clone(),
                    error,
                },
            )
        })?;
        self.original = Some(next);
        Ok(true)
    }

    fn publish(&self, next: &str) -> io::Result<()> {
        static SERIAL: AtomicU64 = AtomicU64::new(0);
        let dir = self
            .path
            .parent()
            .ok_or_else(|| invalid("missing settings file name"))?;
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
                return Err(io::Error::new(
                    io::ErrorKind::InvalidData,
                    FileIssue::Modified,
                ));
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
        Ok(_) => Err(io::Error::new(
            io::ErrorKind::InvalidData,
            FileIssue::NotFile,
        )),
    }
}

#[derive(Debug)]
enum FileIssue {
    Modified,
    NotFile,
}

impl std::fmt::Display for FileIssue {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.write_str(match self {
            Self::Modified => "file changed externally, reopen settings",
            Self::NotFile => "settings path must be a regular file",
        })
    }
}

impl std::error::Error for FileIssue {}

fn detail(error: &io::Error) -> String {
    match error.raw_os_error() {
        Some(code) => format!("{:?} (OS error {code})", error.kind()),
        None => error.to_string(),
    }
}

fn context(action: &str, path: &Path, error: io::Error) -> io::Error {
    io::Error::new(
        error.kind(),
        format!(
            "Cannot {action} settings ({}): {}",
            path.display(),
            detail(&error)
        ),
    )
}

struct SaveFailure {
    path: PathBuf,
    error: io::Error,
}

impl std::fmt::Display for SaveFailure {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        write!(
            f,
            "Cannot save settings ({}): {}",
            self.path.display(),
            detail(&self.error)
        )
    }
}

impl std::fmt::Debug for SaveFailure {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        std::fmt::Display::fmt(self, f)
    }
}

impl std::error::Error for SaveFailure {}

/// Keep localized menu feedback separate from diagnostics for startup and storage.
pub fn save_feedback(error: &io::Error) -> String {
    let Some(failure) = error
        .get_ref()
        .and_then(|e| e.downcast_ref::<SaveFailure>())
    else {
        return error.to_string();
    };
    let reason = match failure
        .error
        .get_ref()
        .and_then(|e| e.downcast_ref::<FileIssue>())
    {
        Some(FileIssue::Modified) => "文件已在别处修改，请重新打开设置".into(),
        Some(FileIssue::NotFile) => "设置路径必须是普通文件".into(),
        None => failure.error.to_string(),
    };
    format!("保存设置失败（{}）：{reason}", failure.path.display())
}
