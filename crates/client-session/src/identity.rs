//! Local UUID, independent of nickname. Called only on the network worker.
use anyhow::{Context, Result};
use std::{
    fs::{File, TryLockError},
    io::{Read, Write},
    path::{Path, PathBuf},
    time::Duration,
};
use tokio::sync::oneshot;

/// Process data root shared by settings and identity. Keep redirected Windows
/// profiles and avoid falling back to the system account in isolated launches.
pub fn user_data_dir() -> Option<PathBuf> {
    let absolute = |key| {
        std::env::var_os(key)
            .map(PathBuf::from)
            .filter(|p| p.is_absolute())
    };
    if cfg!(windows) {
        return absolute("APPDATA");
    }
    if absolute("HOME").is_none() {
        return if cfg!(target_os = "macos") {
            None
        } else {
            absolute("XDG_DATA_HOME")
        };
    }
    directories::BaseDirs::new().map(|dirs| dirs.data_dir().to_owned())
}

pub fn default_path() -> PathBuf {
    if let Some(path) = std::env::var_os("EXA_IDENTITY_PATH") {
        return path.into();
    }
    let base = std::env::var_os("APPDATA")
        .map(PathBuf::from)
        .or_else(|| std::env::var_os("XDG_DATA_HOME").map(PathBuf::from))
        // Identity historically accepts relative roots and uses the Unix layout on macOS.
        .or_else(|| {
            if cfg!(target_os = "macos") {
                None
            } else {
                user_data_dir()
            }
        })
        .or_else(|| std::env::var_os("HOME").map(|p| PathBuf::from(p).join(".local/share")))
        .unwrap_or_else(|| PathBuf::from("save"));
    default_path_in(&base)
}

fn default_path_in(base: &Path) -> PathBuf {
    base.join("exa/client.uuid")
}

pub fn load_or_create(path: &Path) -> Result<[u8; 16]> {
    let lock = open_lock(path)?;
    lock.lock().context("lock client identity")?;
    load_locked(path, lock)
}

pub(crate) async fn load_or_create_cancellable(
    path: &Path,
    shutdown: &mut oneshot::Receiver<()>,
) -> Result<Option<[u8; 16]>> {
    if shutdown.try_recv() != Err(oneshot::error::TryRecvError::Empty) {
        return Ok(None);
    }
    let lock = open_lock(path)?;
    loop {
        match lock.try_lock() {
            Ok(()) => break,
            Err(TryLockError::WouldBlock) => tokio::select! {
                _ = &mut *shutdown => return Ok(None),
                _ = tokio::time::sleep(Duration::from_millis(25)) => {}
            },
            Err(TryLockError::Error(error)) => return Err(error).context("lock client identity"),
        }
    }
    // Cancellation may race with release of the lock. Once publication
    // starts, keep the lock through sync and rename without interruption.
    if shutdown.try_recv() != Err(oneshot::error::TryRecvError::Empty) {
        return Ok(None);
    }
    load_locked(path, lock).map(Some)
}

fn open_lock(path: &Path) -> std::io::Result<File> {
    if let Some(parent) = path.parent().filter(|p| !p.as_os_str().is_empty()) {
        std::fs::create_dir_all(parent)?;
    }
    // Serialize simultaneous first launches; a partial/corrupt identity is never
    // silently replaced with a different character.
    std::fs::OpenOptions::new()
        .create(true)
        .truncate(false)
        .write(true)
        .open(path.with_extension("uuid.lock"))
}

fn load_locked(path: &Path, _lock: File) -> Result<[u8; 16]> {
    match std::fs::File::open(path) {
        Ok(file) => {
            anyhow::ensure!(
                file.metadata()?.len() <= 64,
                "invalid client identity length"
            );
            let mut text = String::new();
            file.take(65).read_to_string(&mut text)?;
            let id = uuid::Uuid::parse_str(text.trim())
                .context("invalid client UUID; original identity preserved")?;
            anyhow::ensure!(!id.is_nil(), "nil client UUID");
            Ok(*id.as_bytes())
        }
        Err(e) if e.kind() == std::io::ErrorKind::NotFound => {
            let id = uuid::Uuid::new_v4();
            let temporary = path.with_extension("uuid.tmp");
            let mut file = std::fs::OpenOptions::new()
                .write(true)
                .create_new(true)
                .open(&temporary)?;
            writeln!(file, "{id}")?;
            file.sync_all()?;
            drop(file);
            std::fs::rename(temporary, path)?;
            Ok(*id.as_bytes())
        }
        Err(e) => Err(e.into()),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn test_root() -> PathBuf {
        Path::new(env!("CARGO_MANIFEST_DIR"))
            .join("../../target/identity-tests")
            .join(uuid::Uuid::new_v4().to_string())
    }

    #[test]
    fn default_identity_uses_only_the_exa_directory() {
        let root = test_root();
        let current = root.join("exa/client.uuid");
        assert_eq!(default_path_in(&root), current);
        let new_id = load_or_create(&current).unwrap();
        assert_eq!(default_path_in(&root), current);
        assert_eq!(load_or_create(&default_path_in(&root)).unwrap(), new_id);
    }
    #[test]
    fn identity_survives_reopen_and_corruption_is_not_replaced() {
        let root = test_root();
        let path = root.join("client.uuid");
        let id = load_or_create(&path).unwrap();
        assert_ne!(id, [0; 16]);
        assert_eq!(load_or_create(&path).unwrap(), id);
        std::fs::write(&path, "broken identity").unwrap();
        assert!(load_or_create(&path).is_err());
        assert_eq!(std::fs::read_to_string(path).unwrap(), "broken identity");
    }

    #[tokio::test]
    async fn waiting_client_uses_the_first_publishers_identity_or_creates_one_after_unlock() {
        for published in [false, true] {
            let path = test_root().join("client.uuid");
            let held = open_lock(&path).unwrap();
            held.lock().unwrap();
            let (_stop, mut shutdown) = oneshot::channel();
            let waiting = load_or_create_cancellable(&path, &mut shutdown);
            tokio::pin!(waiting);
            tokio::select! {
                biased;
                result = &mut waiting => panic!("bypassed identity lock: {result:?}"),
                _ = tokio::task::yield_now() => {}
            }
            assert!(!path.exists());
            let first = uuid::Uuid::new_v4();
            if published {
                std::fs::write(&path, first.to_string()).unwrap();
            }
            drop(held);
            let id = tokio::time::timeout(Duration::from_secs(5), waiting)
                .await
                .unwrap()
                .unwrap()
                .unwrap();
            assert_eq!(load_or_create(&path).unwrap(), id);
            if published {
                assert_eq!(id, *first.as_bytes());
                assert_eq!(std::fs::read_to_string(&path).unwrap(), first.to_string());
            }
        }
    }

    #[tokio::test]
    async fn cancelled_before_acquisition_never_publishes_even_with_a_free_lock() {
        let path = test_root().join("client.uuid");
        let (stop, mut shutdown) = oneshot::channel();
        stop.send(()).unwrap();
        assert!(load_or_create_cancellable(&path, &mut shutdown)
            .await
            .unwrap()
            .is_none());
        assert!(!path.exists());
        assert!(!path.with_extension("uuid.tmp").exists());
        assert!(!path.with_extension("uuid.lock").exists());
    }
}
