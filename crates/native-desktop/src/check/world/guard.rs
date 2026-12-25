//! Require the fixed single-player launcher environment. Check workspace and actual paths before creating out.
use super::{menu, Startup};
use anyhow::{ensure, Context, Result};
use std::{
    env, fs,
    io::Read,
    path::{Path, PathBuf},
};

fn local(path: &Path) -> Result<fs::Metadata> {
    let meta = fs::symlink_metadata(path)?;
    no_redirect(&meta)?;
    Ok(meta)
}

fn no_redirect(meta: &fs::Metadata) -> Result<()> {
    ensure!(!meta.is_symlink(), "Symbolic links prohibited");
    #[cfg(windows)]
    {
        use std::os::windows::fs::MetadataExt;
        ensure!(
            meta.file_attributes() & 0x400 == 0,
            "Reparse points prohibited"
        );
    }
    Ok(())
}

fn check_tree(path: &Path, depth: usize, left: &mut usize) -> Result<()> {
    ensure!(
        depth < 12 && *left > 0,
        "Isolation directory exceeds inspection limit"
    );
    *left -= 1;
    let meta = local(path)?;
    if meta.is_dir() {
        for child in fs::read_dir(path)? {
            check_tree(&child?.path(), depth + 1, left)?;
        }
    } else {
        ensure!(meta.is_file());
    }
    Ok(())
}

pub(in crate::check) const DIRS: [&str; 6] = [
    "HOME",
    "USERPROFILE",
    "APPDATA",
    "LOCALAPPDATA",
    "TEMP",
    "TMP",
];
pub(in crate::check) const FILES: [(&str, &str); 5] = [
    ("EXA_SETTINGS_PATH", "settings.cfg"),
    ("EXA_IDENTITY_PATH", "client.uuid"),
    ("EXA_CERT_PATH", "cert.der"),
    ("EXA_SAVE_PATH", "world3d.bin"),
    ("EXA_COLUMN_DESIGN_PATH", "column-design.json"),
];

pub(in crate::check) fn allowed(key: &str, industry: bool, utility: bool) -> bool {
    if key == "EXA_R10_NATIVE_UTILITY" {
        return utility && !industry;
    }
    if utility && matches!(key, "EXA_R10_NATIVE_WORLD" | "EXA_R10_NATIVE_INDUSTRY") {
        return false;
    }
    if matches!(key, "EXA_R10_NATIVE_WORLD" | "EXA_R10_NATIVE_INDUSTRY") {
        return industry == (key == "EXA_R10_NATIVE_INDUSTRY");
    }
    DIRS.contains(&key)
        || FILES.iter().any(|(k, _)| key == *k)
        || matches!(
            key,
            "SYSTEMROOT"
                | "WINDIR"
                | "EXA_R10_ADAPTER"
                | "EXA_R10_DESKTOP"
                | "EXA_R10_WINDOW_CHECK"
        )
}

#[derive(Clone, Copy)]
enum Station {
    Construction,
    Operation,
}

impl Station {
    fn flag(self) -> &'static str {
        match self {
            Self::Construction => "EXA_R10_NATIVE_STATION",
            Self::Operation => "EXA_R10_NATIVE_OPERATION",
        }
    }

    fn allowed(self, key: &str) -> bool {
        key == self.flag() || key != "EXA_R10_NATIVE_UTILITY" && allowed(key, false, true)
    }
}

fn run_dir<'a>(target: &Path, out: &'a Path) -> Result<&'a Path> {
    let run = out.parent().context("Missing run directory")?;
    menu::run_id(run)?;
    let expected = target.join(run.file_name().unwrap()).join("out");
    ensure!(out.is_absolute() && out.as_os_str() == expected.as_os_str());
    Ok(run)
}

fn check_user(user: &Path, fresh: bool, industry: bool) -> Result<()> {
    check_tree(user, 0, &mut 16384)?;
    for item in fs::read_dir(user)? {
        let name = item?.file_name();
        let name = name
            .to_str()
            .context("Invalid file name in user directory")?;
        ensure!(
            name == ".cache"
                || industry && !fresh && name == "column-design.json"
                || !fresh
                    && matches!(
                        name,
                        "client.uuid"
                            | "client.uuid.lock"
                            | "world3d.bin"
                            | "world3d.bin.lock"
                            | "world3d.chunks"
                            | "world3d.entities"
                            | "world3d.frontier"
                            | "world3d.industry"
                            | "world3d.players"
                    ),
            "Unexpected file in user directory"
        );
    }
    Ok(())
}

pub(in crate::check) struct Guard {
    alternate: Option<&'static str>,
    industry: bool,
    utility: bool,
    station: Option<Station>,
    out: PathBuf,
    user: PathBuf,
    identity: Option<Vec<u8>>,
    manifest: Option<Vec<u8>>,
}

impl Guard {
    pub fn open(out: &Path) -> Result<Self> {
        Self::open_mode(out, false, false, None, None)
    }

    pub fn open_industry(out: &Path) -> Result<Self> {
        Self::open_mode(out, true, false, None, None)
    }

    pub fn open_horizon(out: &Path) -> Result<Self> {
        Self::open_mode(out, false, false, None, Some("EXA_R10_NATIVE_HORIZON"))
    }

    pub fn open_aid(out: &Path) -> Result<Self> {
        Self::open_mode(out, false, false, None, Some("EXA_R10_NATIVE_AID"))
    }

    pub fn open_life(out: &Path) -> Result<Self> {
        Self::open_mode(out, false, false, None, Some("EXA_R10_NATIVE_LIFE"))
    }

    pub fn open_utility(out: &Path) -> Result<Self> {
        Self::open_mode(out, false, true, None, None)
    }

    pub fn open_station(out: &Path) -> Result<Self> {
        Self::open_mode(out, false, false, Some(Station::Construction), None)
    }

    pub fn open_operation(out: &Path) -> Result<Self> {
        Self::open_mode(out, false, false, Some(Station::Operation), None)
    }

    fn open_mode(
        out: &Path,
        industry: bool,
        utility: bool,
        station: Option<Station>,
        alternate: Option<&'static str>,
    ) -> Result<Self> {
        let repo = Path::new(env!("CARGO_MANIFEST_DIR"))
            .parent()
            .unwrap()
            .parent()
            .unwrap();
        let target = repo.join("target");
        let run = run_dir(&target, out)?;
        for ancestor in repo.ancestors() {
            ensure!(local(ancestor)?.is_dir());
        }
        let debug = target.join("debug");
        for path in [&target, run, &debug] {
            ensure!(local(path)?.is_dir());
        }
        let exe = debug.join("exa.exe");
        ensure!(
            local(&exe)?.is_file() && env::current_exe()?.canonicalize()? == exe.canonicalize()?
        );
        for (key, _) in env::vars_os() {
            ensure!(
                key.to_str().is_some_and(|k| if let Some(flag) = alternate {
                    k == flag || k != "EXA_R10_NATIVE_WORLD" && allowed(k, false, false)
                } else if let Some(mode) = station {
                    mode.allowed(k)
                } else {
                    allowed(k, industry, utility)
                }),
                "Unexpected startup environment variable"
            );
        }
        let root = PathBuf::from(env::var_os("SYSTEMROOT").context("Missing system directory")?);
        ensure!(root.is_absolute() && env::var_os("WINDIR").as_deref() == Some(root.as_os_str()));
        ensure!(local(&root)?.is_dir());
        let mut guard = Self {
            alternate,
            industry,
            utility,
            station,
            user: run.join("user"),
            out: out.to_owned(),
            identity: None,
            manifest: None,
        };
        guard.verify(false)?;
        if utility || station.is_some() {
            let initial = match station {
                Some(Station::Construction) => crate::check::station::fixture::verify(run)?,
                Some(Station::Operation) => crate::check::station::fixture::operation(run)?,
                None => crate::check::utility::fixture::verify(run)?,
            };
            guard.identity = Some(initial.identity);
            guard.manifest = Some(initial.manifest);
            return Ok(guard);
        }
        ensure!(
            fs::read_dir(&guard.user)?.next().is_none(),
            "Empty user directory required"
        );
        Ok(guard)
    }

    pub fn startup(&self) -> Result<Startup> {
        let start = menu::startup(&self.user)?;
        ensure!(
            start
                .paths
                .world(!self.industry && self.alternate != Some("EXA_R10_NATIVE_HORIZON"))
                == self.user.join("world3d.bin")
        );
        Ok(start)
    }

    pub fn verify(&self, created: bool) -> Result<()> {
        let run = self.out.parent().unwrap();
        let target = run.parent().unwrap();
        for p in [target, run, &self.user] {
            ensure!(local(p)?.is_dir());
        }
        ensure!(
            self.user.canonicalize()?
                == target
                    .canonicalize()?
                    .join(run.file_name().unwrap())
                    .join("user")
        );
        if created {
            ensure!(
                local(&self.out)?.is_dir()
                    && self.out.canonicalize()? == run.canonicalize()?.join("out")
            );
        }
        let same = |key, path: &Path| -> Result<()> {
            ensure!(
                env::var_os(key).as_deref() == Some(path.as_os_str()),
                "Isolation path mismatch for {key}"
            );
            Ok(())
        };
        same("EXA_R10_WINDOW_CHECK", &self.out)?;
        for key in DIRS {
            same(key, &self.user)?;
        }
        for (key, name) in FILES {
            let path = self.user.join(name);
            same(key, &path)?;
            match fs::symlink_metadata(&path) {
                Ok(meta) => {
                    no_redirect(&meta)?;
                    ensure!(
                        meta.is_file()
                            && (matches!(name, "world3d.bin" | "client.uuid")
                                || self.industry && name == "column-design.json"),
                        "Unexpected file {name}"
                    );
                }
                Err(error) if error.kind() == std::io::ErrorKind::NotFound => {}
                Err(error) => return Err(error.into()),
            }
        }
        let (required, forbidden) = if let Some(flag) = self.alternate {
            ensure!(env::var_os("EXA_R10_NATIVE_INDUSTRY").is_none());
            (flag, "EXA_R10_NATIVE_WORLD")
        } else if let Some(mode) = self.station {
            ensure!(env::var_os("EXA_R10_NATIVE_INDUSTRY").is_none());
            (mode.flag(), "EXA_R10_NATIVE_WORLD")
        } else if self.utility {
            ensure!(env::var_os("EXA_R10_NATIVE_INDUSTRY").is_none());
            ("EXA_R10_NATIVE_UTILITY", "EXA_R10_NATIVE_WORLD")
        } else if self.industry {
            ("EXA_R10_NATIVE_INDUSTRY", "EXA_R10_NATIVE_WORLD")
        } else {
            ("EXA_R10_NATIVE_WORLD", "EXA_R10_NATIVE_INDUSTRY")
        };
        ensure!(
            env::var(required)? == "1"
                && env::var_os(forbidden).is_none()
                && env::var_os("EXA_R10_NATIVE_MENU").is_none()
        );
        for mode in [Station::Construction, Station::Operation] {
            ensure!(required == mode.flag() || env::var_os(mode.flag()).is_none());
        }
        ensure!(self.utility || env::var_os("EXA_R10_NATIVE_UTILITY").is_none());
        ensure!(env::var("EXA_R10_ADAPTER")? == "AMD Radeon RX 7900 XTX");
        let desktop = crate::isolation::verify()?;
        let id = desktop
            .strip_prefix("exa-r10-")
            .context("Desktop name mismatch")?;
        ensure!(id.len() == 32 && id.bytes().all(|b| matches!(b, b'0'..=b'9' | b'a'..=b'f')));
        Ok(())
    }

    /// Traverse at startup, shutdown and exit only to avoid walking chunk directories on every frame.
    pub fn boundary(&self, fresh: bool) -> Result<()> {
        self.verify(true)?;
        check_user(&self.user, fresh, self.industry)
    }

    pub fn identity(&mut self) -> Result<()> {
        let path = self.user.join("client.uuid");
        ensure!(local(&path)?.is_file());
        let mut bytes = vec![];
        fs::File::open(path)?.take(65).read_to_end(&mut bytes)?;
        if self.utility || self.station.is_some() {
            ensure!(
                bytes.len() == 36 && self.identity.as_ref() == Some(&bytes),
                "Survival save identity changed"
            );
            return Ok(());
        }
        ensure!(bytes.len() == 37 && bytes.last() == Some(&b'\n'));
        ensure!(
            *self.identity.get_or_insert_with(|| bytes.clone()) == bytes,
            "Run identity changed"
        );
        Ok(())
    }

    /// Check isolated manifest commit and lock release. Ordinary reopening validates decoding and character restoration.
    pub fn stopped(&mut self, changed: bool) -> Result<usize> {
        self.boundary(false)?;
        self.identity()?;
        let lock = fs::File::options()
            .write(true)
            .open(self.user.join("world3d.bin.lock"))?;
        lock.try_lock()
            .context("World still locked after shutdown")?;
        let _identity_lock = if self.alternate.is_some() {
            let file = fs::File::options()
                .write(true)
                .open(self.user.join("client.uuid.lock"))?;
            ensure!(lock.metadata()?.len() == 0 && file.metadata()?.len() == 0);
            file.try_lock()
                .context("Identity still locked after shutdown")?;
            Some(file)
        } else {
            None
        };
        let data = if self.utility || self.station.is_some() {
            let client = fs::File::options()
                .write(true)
                .open(self.user.join("client.uuid.lock"))?;
            ensure!(lock.metadata()?.len() == 0 && client.metadata()?.len() == 0);
            client
                .try_lock()
                .context("Identity still locked after shutdown")?;
            let saved = if self.station.is_some() {
                crate::check::station::fixture::saved
            } else {
                crate::check::utility::fixture::saved
            };
            saved(
                &self.user,
                self.identity
                    .as_deref()
                    .context("Missing initial identity")?,
                &lock,
                &client,
            )?
        } else {
            let mut data = vec![];
            fs::File::open(self.user.join("world3d.bin"))?
                .take(1 << 20)
                .read_to_end(&mut data)?;
            data
        };
        ensure!(data.starts_with(b"DNG3D001") && data.len() > 8 && data.len() < 1 << 20);
        ensure!(
            changed == (self.manifest.as_ref() != Some(&data)),
            "Invalid manifest commit state"
        );
        let len = data.len();
        self.manifest = Some(data);
        Ok(len)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn reject_aliases_other_roots_and_preexisting_data() -> Result<()> {
        let target = Path::new(env!("CARGO_MANIFEST_DIR"))
            .parent()
            .unwrap()
            .parent()
            .unwrap()
            .join("target");
        let id = "r10-native-0123456789abcdef0123456789abcdef";
        let run = target.join(id);
        ensure!(run_dir(&target, &run.join("out"))? == run);
        for invalid in [
            run.join("user"),
            run.join("user/../out"),
            target.join("other").join(id).join("out"),
            target.join(id.to_uppercase()).join("out"),
            target.join("r10-native-a/out"),
        ] {
            ensure!(run_dir(&target, &invalid).is_err());
        }
        for name in ["client.uuid", "cert.der", "world3d.bin", "world3d.players"] {
            let user = super::super::tests::user();
            fs::write(user.join(name), [])?;
            ensure!(check_user(&user, true, false).is_err());
            ensure!(check_user(&user, true, true).is_err());
        }
        Ok(())
    }

    #[test]
    fn station_environment_is_separate() {
        for mode in [Station::Construction, Station::Operation] {
            for key in ["EXA_R10_NATIVE_STATION", "EXA_R10_NATIVE_OPERATION"] {
                assert_eq!(mode.allowed(key), key == mode.flag());
            }
        }
        for key in [
            "EXA_R10_NATIVE_UTILITY",
            "EXA_R10_NATIVE_MENU",
            "EXA_R10_NATIVE_WORLD",
            "EXA_R10_NATIVE_INDUSTRY",
            "EXA_UTILITY_RUN",
        ] {
            assert!(!Station::Construction.allowed(key) && !Station::Operation.allowed(key));
        }
        for (industry, utility) in [(false, false), (true, false), (false, true)] {
            assert!(!allowed("EXA_R10_NATIVE_STATION", industry, utility));
            assert!(!allowed("EXA_R10_NATIVE_OPERATION", industry, utility));
        }
    }

    #[test]
    fn external_overrides_and_legacy_variables_are_rejected() {
        assert!(allowed("EXA_R10_NATIVE_UTILITY", false, true));
        for key in [
            "EXA_R10_NATIVE_INDUSTRY",
            "EXA_R10_NATIVE_WORLD",
            "EXA_R10_NATIVE_MENU",
            "EXA_SERVER",
        ] {
            assert!(!allowed(key, false, true));
        }
        for industry in [true, false] {
            assert!(!allowed("EXA_R10_NATIVE_UTILITY", industry, false));
        }
        for k in [
            "EXA_SERVER",
            "CDDA_SAVE_PATH",
            "EXA_R10_NATIVE_MENU",
            "EXA_SEED",
            "PATH",
        ] {
            assert!(!allowed(k, false, false) && !allowed(k, true, false));
        }
        assert!(allowed("EXA_R10_NATIVE_WORLD", false, false));
        assert!(!allowed("EXA_R10_NATIVE_WORLD", true, false));
        assert!(allowed("EXA_R10_NATIVE_INDUSTRY", true, false));
        assert!(!allowed("EXA_R10_NATIVE_INDUSTRY", false, false));
        assert!(allowed("EXA_SAVE_PATH", false, false));
    }

    #[test]
    fn only_industry_accepts_a_completed_design_after_startup() -> Result<()> {
        let user = super::super::tests::user();
        fs::write(user.join("column-design.json"), [])?;
        ensure!(check_user(&user, true, true).is_err());
        ensure!(check_user(&user, false, false).is_err());
        check_user(&user, false, true)?;
        fs::write(user.join(".column-1-1.tmp"), [])?;
        ensure!(check_user(&user, false, true).is_err());
        let user = super::super::tests::user();
        fs::write(user.join("cert.der"), [])?;
        ensure!(check_user(&user, false, true).is_err());
        Ok(())
    }
}
