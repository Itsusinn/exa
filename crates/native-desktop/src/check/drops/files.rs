//! Limit each participant to the two pre-created accounts and the isolated server.
use super::*;
use crate::check::{
    menu,
    utility::fixture::{plain, read, uuid},
    world::guard::{allowed, DIRS, FILES},
};
use std::net::{Ipv4Addr, SocketAddrV4};

pub(in crate::check) struct Files {
    pub startup: Startup,
    pub identity: PathBuf,
    pub owner: bool,
    pub total: usize,
    pub out: PathBuf,
    other: PathBuf,
    _pins: Vec<File>,
}

fn address(raw: &str) -> Result<SocketAddrV4> {
    let a = raw.parse::<SocketAddrV4>()?;
    ensure!(a.ip() == &Ipv4Addr::LOCALHOST && a.port() != 0 && raw == a.to_string());
    Ok(a)
}

fn number(raw: &str) -> Result<i64> {
    let n = raw.parse::<i64>()?;
    ensure!(n > 0 && raw == n.to_string());
    Ok(n)
}

#[derive(Clone, Copy)]
pub(in crate::check) enum Fixture {
    Drops,
    Rescue,
}

impl Files {
    pub fn open(out: &Path, fixture: Fixture) -> Result<Self> {
        let dir = out.parent().context("Missing participant")?;
        let root = dir.parent().context("Missing run")?;
        menu::run_id(root)?;
        let target = Path::new(env!("CARGO_MANIFEST_DIR"))
            .parent()
            .unwrap()
            .parent()
            .unwrap()
            .join("target");
        let user = dir.join("user");
        let role = dir
            .file_name()
            .and_then(|s| s.to_str())
            .context("Invalid role")?;
        ensure!(matches!(role, "alice" | "bob"));
        let owner = role == "alice";
        let other = root.join(if owner { "bob" } else { "alice" });
        ensure!(
            out.as_os_str()
                == target
                    .join(root.file_name().unwrap())
                    .join(role)
                    .join("out")
                    .as_os_str()
        );
        let mut pins = Vec::new();
        for p in target
            .ancestors()
            .collect::<Vec<_>>()
            .into_iter()
            .rev()
            .chain([root, dir, &user, &other])
        {
            pins.push(plain(p, true)?);
        }
        ensure!(env::current_dir()?.canonicalize()? == dir.canonicalize()?);
        ensure!(
            env::current_exe()?.canonicalize()? == target.join("debug/exa.exe").canonicalize()?
        );
        let (flag, prefix) = match fixture {
            Fixture::Drops => ("EXA_R10_NATIVE_DROPS", "m9t"),
            Fixture::Rescue => ("EXA_R10_NATIVE_RESCUE", "m9j"),
        };
        ensure!(env::var(flag)? == "1");
        for (key, _) in env::vars_os() {
            let k = key.to_str().context("Invalid environment")?;
            ensure!(k == flag || k != "EXA_R10_NATIVE_WORLD" && allowed(k, false, false));
        }
        let os = PathBuf::from(env::var_os("SYSTEMROOT").context("Missing system directory")?);
        ensure!(os.is_absolute() && env::var_os("WINDIR").as_deref() == Some(os.as_os_str()));
        let source = number(&String::from_utf8(read(&root.join("source"), 19)?)?)?;
        let world = target.join(format!("{prefix}-world-{source}"));
        pins.push(plain(&world, true)?);
        ensure!(read(&world.join("windows"), 43)? == root.file_name().unwrap().as_encoded_bytes());
        let total = match fixture {
            Fixture::Rescue => {
                let initial = read(&world.join("inventory.mpk"), 1 << 20)?;
                ensure!(initial.first() == Some(&0x92));
                0
            }
            Fixture::Drops => match read(&world.join("count"), 6)?.as_slice() {
                b"1026" => 1026,
                b"100000" => 100_000,
                _ => anyhow::bail!("Unknown fixture size"),
            },
        };
        let identity = world.join(format!("{role}.uuid"));
        ensure!(uuid(&read(&identity, 36)?));
        let same = |k: &str, p: &Path| -> Result<()> {
            ensure!(
                env::var_os(k).as_deref() == Some(p.as_os_str()),
                "Unexpected path for {k}"
            );
            Ok(())
        };
        for key in DIRS {
            same(key, &user)?;
        }
        for (key, name) in FILES {
            if key == "EXA_IDENTITY_PATH" {
                same(key, &identity)?;
            } else {
                same(key, &user.join(name))?;
                if key != "EXA_CERT_PATH" {
                    ensure!(!user.join(name).try_exists()?);
                }
            }
        }
        let cert = user.join("cert.der");
        let bytes = read(&cert, 16384)?;
        ensure!(!bytes.is_empty() && bytes == read(&root.join("server.der"), 16384)?);
        let server = String::from_utf8(read(&root.join("address"), 21)?)?;
        address(&server)?;
        let startup = Startup::resolve(
            [
                "--connect",
                "--server",
                &server,
                "--name",
                role,
                "--cert",
                cert.to_str().context("Invalid certificate path")?,
            ],
            &user,
            Some(&user),
            |k| match k {
                "EXA_SETTINGS_PATH" | "EXA_SAVE_PATH" | "EXA_COLUMN_DESIGN_PATH" => env::var_os(k),
                _ => None,
            },
        )?;
        ensure!(startup.features.v6);
        Ok(Self {
            startup,
            identity,
            owner,
            total,
            out: out.to_owned(),
            other,
            _pins: pins,
        })
    }

    pub fn marker(&self, name: &str) -> Result<()> {
        File::create_new(self.out.join(name))?;
        Ok(())
    }

    pub fn peer(&self, name: &str) -> Result<bool> {
        let dir = self.other.join("out");
        if !dir.try_exists()? {
            return Ok(false);
        }
        let _pin = plain(&dir, true)?;
        let marker = dir.join(name);
        if !marker.try_exists()? {
            return Ok(false);
        }
        // Another process may still own the creation handle.
        let file = crate::check::utility::fixture::open_plain(&marker, false, true)?;
        crate::check::utility::fixture::single(&file)?;
        ensure!(file.metadata()?.len() == 0);
        Ok(true)
    }
}

#[test]
fn endpoints_and_sources_are_canonical() {
    assert!(address("127.0.0.1:49152").is_ok());
    for s in [
        "127.0.0.1:0",
        "127.0.0.2:1234",
        "localhost:80",
        "0.0.0.0:80",
        "127.0.0.1:080",
    ] {
        assert!(address(s).is_err());
    }
    for s in ["0", "01", "+1", "../1", "-1", "9 "] {
        assert!(number(s).is_err());
    }
}
