//! Claim a fresh survival save, then bind a separate, time-limited loopback server.
use super::*;
use std::{
    collections::BTreeSet,
    io::Write,
    net::UdpSocket,
    os::windows::process::CommandExt,
    process::{Child, Command, Stdio},
    time::{Duration, Instant},
};
use utility::{archive, disk, fixture::exact};

pub(super) fn snapshot(world: &Path, saved: bool, scenario: Scenario) -> Result<Value> {
    let rescue = scenario == Scenario::Rescue;
    let extra = if rescue { "inventory.mpk" } else { "count" };
    let mut top = BTreeSet::from(["world.bin", "alice.uuid", "bob.uuid", extra].map(str::to_owned));
    top.extend(archive::KINDS.map(|(kind, _)| format!("world.{kind}")));
    if saved {
        top.extend(
            [
                "windows",
                "world.bin.lock",
                "alice.uuid.lock",
                "bob.uuid.lock",
            ]
            .map(str::to_owned),
        );
    }
    exact(world, top)?;
    let a = read(&world.join("alice.uuid"), 36)?;
    let b = read(&world.join("bob.uuid"), 36)?;
    ensure!(a != b);
    let mut state = if rescue {
        let initial = read(&world.join(extra), 1 << 20)?;
        ensure!(initial.first() == Some(&0x92));
        json!({"initial_inventory":sha256(&initial)})
    } else {
        let total = match read(&world.join(extra), 6)?.as_slice() {
            b"1026" => 1026,
            b"100000" => 100_000,
            _ => bail!("Invalid ground fixture count"),
        };
        json!({"count":total})
    };
    let data = read(&world.join("world.bin"), 1 << 20)?;
    let range = if saved { -2..=4 } else { -1..=3 };
    let z = if saved && rescue {
        -1..=5
    } else {
        range.clone()
    };
    let manifest = archive::columns(&data, range, z)?;
    let key = manifest.generation;
    state["profiles"] = json!([sha256(&a), sha256(&b)]);
    state["manifest"] = json!(sha256(&data));
    let index = format!("{key}.rkyv");
    let mut budget = 128 << 20;
    for (kind, magic) in archive::KINDS {
        let dir = world.join(format!("world.{kind}"));
        let _pin = directory(&dir)?;
        let bytes = read(&dir.join(&index), budget.min(32 << 20))?;
        budget -= bytes.len() as u64;
        let body = archive::payload(&bytes, magic)?;
        state[kind] = json!(sha256(&bytes));
        let mut names = BTreeSet::from([index.clone()]);
        match kind {
            "players" => {
                archive::player(body, &a)?;
                archive::player(body, &b)?;
            }
            "chunks" => {
                let refs = disk::regions(body, key, archive::Phase::Saved)?;
                if !saved {
                    ensure!(refs.keys().eq(manifest.regions.iter()));
                }
                for (name, generation) in refs {
                    let part = read(&dir.join(&name), budget.min(32 << 20))?;
                    budget -= part.len() as u64;
                    disk::chunk(archive::payload(&part, b"DNGCHK01")?, generation)?;
                    ensure!(names.insert(name.clone()));
                    state["regions"][name] = json!(sha256(&part));
                }
            }
            _ => ensure!(body.windows(36).any(|v| v == key.as_bytes())),
        }
        exact(&dir, names)?;
    }
    Ok(state)
}

pub(super) fn stopped(
    world: &Path,
    run: &Path,
    before: &Value,
    scenario: Scenario,
) -> Result<Value> {
    let _pins = pin(world)?;
    let _locks = ["world.bin.lock", "alice.uuid.lock", "bob.uuid.lock"]
        .map(|p| disk::lock(&world.join(p)))
        .into_iter()
        .collect::<Result<Vec<_>>>()?;
    ensure!(read(&world.join("windows"), 43)? == run.file_name().unwrap().as_encoded_bytes());
    let after = snapshot(world, true, scenario)?;
    ensure!(
        after["profiles"] == before["profiles"]
            && after["count"] == before["count"]
            && after["initial_inventory"] == before["initial_inventory"]
            && after["manifest"] != before["manifest"]
    );
    Ok(after)
}

pub(in super::super) struct Host(Child);

impl Host {
    pub fn start(exe: &Path, run: &Path, world: &Path) -> Result<Self> {
        let address = UdpSocket::bind("127.0.0.1:0")?.local_addr()?.to_string();
        create(&run.join("address"), address.as_bytes())?;
        let log = File::create_new(run.join("server.log"))?;
        let cert = run.join("server.der");
        let system = env::var_os("SYSTEMROOT").context("Missing system root")?;
        let child = Command::new(exe)
            .creation_flags(0x08000000)
            .current_dir(run)
            .env_clear()
            .env("SYSTEMROOT", &system)
            .env("WINDIR", &system)
            .env("TMP", run)
            .env("TEMP", run)
            .env("USERPROFILE", run)
            .env("EXA_BIND", address)
            .env("EXA_GAME_MODE", "survival")
            .env("EXA_SAVE_PATH", world.join("world.bin"))
            .env("EXA_CERT_PATH", &cert)
            .env("EXA_RUN_SECONDS", "180")
            .env("EXA_SHUTDOWN_ON_STDIN_CLOSE", "1")
            .stdin(Stdio::piped())
            .stdout(log.try_clone()?)
            .stderr(log)
            .spawn()?;
        let mut host = Self(child);
        writeln!(File::create_new(run.join("server.pid"))?, "{}", host.0.id())?;
        let until = Instant::now() + Duration::from_secs(30);
        while !cert.try_exists()? || cert.metadata()?.len() == 0 {
            ensure!(
                host.0.try_wait()?.is_none() && Instant::now() < until,
                "Server startup failed"
            );
            thread::sleep(Duration::from_millis(25));
        }
        Ok(host)
    }
    pub fn pid(&self) -> u32 {
        self.0.id()
    }
    pub fn stop(mut self) -> Result<()> {
        ensure!(self.0.try_wait()?.is_none(), "Server already stopped");
        drop(self.0.stdin.take());
        self.wait()
    }
    fn wait(&mut self) -> Result<()> {
        let until = Instant::now() + Duration::from_secs(35);
        loop {
            if let Some(status) = self.0.try_wait()? {
                ensure!(status.success(), "Server exited with {status}");
                return Ok(());
            }
            ensure!(Instant::now() < until, "Server stop timeout");
            thread::sleep(Duration::from_millis(25));
        }
    }
}

impl Drop for Host {
    fn drop(&mut self) {
        if self.0.stdin.take().is_some() && self.wait().is_ok() {
            return;
        }
        if !matches!(self.0.try_wait(), Ok(Some(_))) {
            let _ = self.0.kill();
            let _ = self.0.wait();
        }
    }
}
