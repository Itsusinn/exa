//! One-use D2 fixture, independent server process and cold client paths.
use super::super::archive::{
    archive, index, lock, manifest, names, pin, plain, read, uuid, ARCHIVES,
};
use super::{Checkpoint, Run, NAMES};
use anyhow::{ensure, Context, Result};
use exa_client_runtime::settings::Startup;
use std::{
    fs::{self, File},
    io::Write,
    net::UdpSocket,
    path::{Path, PathBuf},
    process::{Child, Command, Stdio},
    thread,
    time::{Duration, Instant},
};

pub(in super::super) fn world(root: &Path, ids: &[Vec<u8>], initial: bool) -> Result<String> {
    let world = read(&root.join("world.bin"), 1 << 20)?;
    let (key, regions) = manifest(&world, initial, false)?;
    let mut budget = 128 << 20;
    for (name, magic) in ARCHIVES {
        let dir = root.join(format!("world.{name}"));
        let _pin = pin(&dir)?;
        let mut entries = names(&dir, 5)?;
        let file = format!("{key}.rkyv");
        ensure!(entries.remove(&file));
        let data = archive(&dir.join(file), magic, &mut budget)?;
        let body = &data[16..];
        match name {
            "chunks" => {
                for (file, generation) in index(body, key, regions.clone(), initial)? {
                    ensure!(entries.remove(&file));
                    let region = archive(&dir.join(file), b"DNGCHK01", &mut budget)?;
                    ensure!(region[16..].windows(36).any(|s| s == generation));
                }
            }
            "players" => {
                for bytes in ids {
                    let identity =
                        u128::from_str_radix(&std::str::from_utf8(bytes)?.replace('-', ""), 16)?
                            .to_be_bytes();
                    ensure!(body.windows(16).filter(|s| *s == identity).count() == 1);
                }
            }
            _ => ensure!(body.windows(36).any(|s| s == key.as_bytes())),
        }
        ensure!(entries.is_empty());
    }
    Ok(key.to_owned())
}

pub(super) struct Round {
    root: PathBuf,
    dir: PathBuf,
    server: PathBuf,
    ids: [Vec<u8>; 2],
    generation: String,
    pub prior: Option<Checkpoint>,
    _pins: Vec<File>,
}

impl Round {
    pub fn claim() -> Result<Self> {
        let id = std::env::var("EXA_UTILITY_PEER")?;
        ensure!(uuid(id.as_bytes()));
        let phase = std::env::var("EXA_UTILITY_PHASE")?;
        ensure!(matches!(phase.as_str(), "live" | "reopen"));
        let target = Path::new(env!("CARGO_MANIFEST_DIR"))
            .parent()
            .unwrap()
            .parent()
            .unwrap()
            .join("target");
        let mut pins = vec![pin(&target)?, pin(&target.join("debug"))?];
        let server = target
            .join("debug")
            .join(format!("exa-server{}", std::env::consts::EXE_SUFFIX));
        // Cargo hard-links this read-only executable to its build output. Save files still require one link.
        pins.push(plain(&server, false)?);
        let mut root = target;
        for part in ["r6-d2-validation", "quic", &id] {
            root.push(part);
            pins.push(pin(&root)?);
        }
        let mut top = names(&root, 12)?;
        for name in [
            "world.bin",
            "utility-peer.txt",
            "alice.uuid",
            "bob.uuid",
            "world.chunks",
            "world.entities",
            "world.frontier",
            "world.players",
            "world.industry",
        ] {
            ensure!(top.remove(name));
        }
        ensure!(read(&root.join("utility-peer.txt"), 36)? == id.as_bytes());
        let mut ids = [Vec::new(), Vec::new()];
        for (i, name) in NAMES.iter().enumerate() {
            ids[i] = read(
                &root.join(format!("{}.uuid", name.to_ascii_lowercase())),
                36,
            )?;
            ensure!(uuid(&ids[i]));
        }
        ensure!(ids[0] != ids[1]);
        let prior = if phase == "live" {
            None
        } else {
            ensure!(top.remove("native-live") && top.remove("world.bin.lock"));
            let _guard = lock(&root.join("world.bin.lock"))?;
            let dir = root.join("native-live");
            pins.push(pin(&dir)?);
            let data = read(&dir.join("completed.json"), 1024)?;
            let (winners, revisions) = serde_json::from_slice(&data)?;
            let c = Checkpoint { winners, revisions };
            c.validate()?;
            Some(c)
        };
        ensure!(top.is_empty());
        let generation = world(&root, &ids, prior.is_none())?;
        let dir = root.join(format!("native-{phase}"));
        fs::create_dir(&dir)?;
        pins.push(pin(&dir)?);
        Ok(Self {
            root,
            dir,
            server,
            ids,
            generation,
            prior,
            _pins: pins,
        })
    }

    pub fn start(&self) -> Result<Host> {
        let host = Host::start(&self.server, &self.dir, &self.root.join("world.bin"))?;
        let der = read(&host.cert, 65536)?;
        if self.prior.is_some() {
            ensure!(der != read(&self.root.join("native-live/server.der"), 65536)?);
        }
        Ok(host)
    }

    pub fn client(&self, host: &Host, i: usize) -> Result<Run> {
        let dir = self.dir.join(NAMES[i]);
        fs::create_dir(&dir)?;
        let path = dir.join("identity");
        let mut out = File::create_new(&path)?;
        out.write_all(&self.ids[i])?;
        out.sync_all()?;
        drop(out);
        host.connect(&dir, NAMES[i], path)
    }

    pub fn stopped(&self) -> Result<()> {
        let _lock = lock(&self.root.join("world.bin.lock"))?;
        for (name, id) in NAMES.iter().zip(&self.ids) {
            let dir = self.dir.join(name);
            let _pin = pin(&dir)?;
            let _identity = lock(&dir.join("identity.uuid.lock"))?;
            ensure!(read(&dir.join("identity"), 36)? == *id);
            ensure!(
                read(
                    &self
                        .root
                        .join(format!("{}.uuid", name.to_ascii_lowercase())),
                    36
                )? == *id
            );
        }
        ensure!(world(&self.root, &self.ids, false)? != self.generation);
        Ok(())
    }

    pub fn finish(&self, result: Checkpoint) -> Result<()> {
        result.validate()?;
        let mut file = File::create_new(self.dir.join("completed.json"))?;
        file.write_all(&serde_json::to_vec(&(result.winners, result.revisions))?)?;
        file.sync_all()?;
        Ok(())
    }
}

pub(in super::super) struct Host {
    child: Child,
    address: String,
    cert: PathBuf,
}
impl Host {
    pub(in super::super) fn start(server: &Path, dir: &Path, save: &Path) -> Result<Self> {
        Self::start_mode(server, dir, save, true)
    }

    pub(in super::super) fn start_mode(
        server: &Path,
        dir: &Path,
        save: &Path,
        survival: bool,
    ) -> Result<Self> {
        let address = UdpSocket::bind("127.0.0.1:0")?.local_addr()?.to_string();
        let log = File::create_new(dir.join("server.log"))?;
        let mut cmd = Command::new(server);
        #[cfg(windows)]
        {
            use std::os::windows::process::CommandExt;
            cmd.creation_flags(0x08000000);
        }
        for (key, _) in std::env::vars_os() {
            if ["EXA_", "CDDA_"]
                .iter()
                .any(|prefix| key.to_string_lossy().starts_with(prefix))
            {
                cmd.env_remove(key);
            }
        }
        let cert = dir.join("server.der");
        let child = cmd
            .current_dir(dir)
            .env("EXA_BIND", &address)
            .env(
                "EXA_GAME_MODE",
                if survival { "survival" } else { "sandbox" },
            )
            .env("EXA_SAVE_PATH", save)
            .env("EXA_CERT_PATH", &cert)
            .env("EXA_RUN_SECONDS", "180")
            .env("EXA_SHUTDOWN_ON_STDIN_CLOSE", "1")
            .stdin(Stdio::piped())
            .stdout(log.try_clone()?)
            .stderr(log)
            .spawn()?;
        eprintln!("Independent server PID {}, address {address}", child.id());
        let mut host = Host {
            child,
            address,
            cert,
        };
        let until = Instant::now() + Duration::from_secs(30);
        while !host.cert.try_exists()? || host.cert.metadata()?.len() == 0 {
            ensure!(
                host.child.try_wait()?.is_none() && Instant::now() < until,
                "Server not ready"
            );
            thread::sleep(Duration::from_millis(20));
        }
        let der = read(&host.cert, 65536)?;
        ensure!(!der.is_empty());
        Ok(host)
    }

    pub(in super::super) fn connect(&self, dir: &Path, name: &str, path: PathBuf) -> Result<Run> {
        Self::connect_at(&self.address, &self.cert, dir, name, path)
    }

    pub(in super::super) fn address(&self) -> &str {
        &self.address
    }

    pub(in super::super) fn connect_at(
        address: &str,
        cert: &Path,
        dir: &Path,
        name: &str,
        path: PathBuf,
    ) -> Result<Run> {
        let socket = address.parse::<std::net::SocketAddrV4>()?;
        ensure!(socket.ip().is_loopback() && socket.port() != 0);
        let cert = cert.to_str().context("Invalid certificate path")?;
        let start = Startup::resolve(
            [
                "--connect",
                "--server",
                address,
                "--name",
                name,
                "--cert",
                cert,
            ],
            dir,
            Some(dir),
            |key| match key {
                "EXA_SETTINGS_PATH" => Some(dir.join("preferences.cfg").into_os_string()),
                "EXA_SAVE_PATH" => Some(dir.join("unused.bin").into_os_string()),
                _ => None,
            },
        )?;
        Run::open_with(start, path)
    }

    pub fn stop(&mut self) -> Result<()> {
        ensure!(
            self.child.try_wait()?.is_none(),
            "Server exited before disconnect"
        );
        drop(self.child.stdin.take());
        let end = Instant::now() + Duration::from_secs(35);
        loop {
            if let Some(status) = self.child.try_wait()? {
                ensure!(status.success(), "Server exited with {status}");
                return Ok(());
            }
            ensure!(Instant::now() < end, "Server shutdown timeout");
            thread::sleep(Duration::from_millis(25));
        }
    }
}
impl Drop for Host {
    fn drop(&mut self) {
        if !matches!(self.child.try_wait(), Ok(Some(_))) {
            let _ = self.child.kill();
            let _ = self.child.wait();
        }
    }
}
