//! Run two independent native test executables and one standalone server.

use super::*;
use std::{
    path::PathBuf,
    process::{Child, Command, Stdio},
    thread,
};

pub(super) const CLIENTS: [&str; 2] = ["alice", "bob"];
pub(super) fn root() -> PathBuf {
    Path::new(env!("CARGO_MANIFEST_DIR"))
        .parent()
        .unwrap()
        .join("target")
}

// Allow a rendezvous without polling either network queue.
pub(super) fn barrier(user: &Path, other: &Path, phase: &str) -> Result<()> {
    fs::File::create_new(user.join(phase))?;
    let end = Instant::now() + Duration::from_secs(12);
    while !other.join(phase).try_exists()? {
        ensure!(Instant::now() < end, "Other client did not reach {phase}");
        thread::sleep(Duration::from_millis(4));
    }
    ensure!(read(&other.join(phase), 0)?.is_empty());
    Ok(())
}

struct Participant(Child);
impl Drop for Participant {
    fn drop(&mut self) {
        if !matches!(self.0.try_wait(), Ok(Some(_))) {
            let _ = self.0.kill();
            let _ = self.0.wait();
        }
    }
}

fn spawn(live: &Path, role: &str, address: &str, entry: &str) -> Result<Participant> {
    let log = fs::File::create_new(live.join(format!("{role}.log")))?;
    let mut command = Command::new(std::env::current_exe()?);
    #[cfg(windows)]
    {
        use std::os::windows::process::CommandExt;
        command.creation_flags(0x08000000);
    }
    let child = command
        .args([
            "--ignored",
            "--exact",
            entry,
            "--test-threads=1",
            "--nocapture",
        ])
        .env("EXA_CONTEST_ROLE", role)
        .env("EXA_CONTEST_ADDRESS", address)
        .stdin(Stdio::null())
        .stdout(log.try_clone()?)
        .stderr(log)
        .spawn()?;
    eprintln!("Client {role} PID {}", child.id());
    Ok(Participant(child))
}

fn clients(live: &Path, host: &Host, entry: &str) -> Result<()> {
    let mut clients = [
        spawn(live, CLIENTS[0], host.address(), entry)?,
        spawn(live, CLIENTS[1], host.address(), entry)?,
    ];
    let end = Instant::now() + Duration::from_secs(110);
    loop {
        let mut done = true;
        for (name, client) in CLIENTS.into_iter().zip(&mut clients) {
            match client.0.try_wait()? {
                Some(status) => ensure!(status.success(), "Client {name} exited with {status}"),
                None => done = false,
            }
        }
        if done {
            break;
        }
        ensure!(Instant::now() < end, "Client pair timed out");
        thread::sleep(Duration::from_millis(30));
    }
    for name in CLIENTS {
        let log = read(&live.join(format!("{name}.log")), 1 << 20)?;
        ensure!(
            std::str::from_utf8(&log)?.contains("test result: ok. 1 passed; 0 failed; 0 ignored;")
        );
    }
    Ok(())
}

pub(super) fn serve(
    dir: PathBuf,
    entry: &'static str,
    review: fn(&Path) -> Result<()>,
) -> Result<()> {
    serve_round(dir, entry, review, false)
}

pub(super) fn serve_round(
    dir: PathBuf,
    entry: &'static str,
    review: fn(&Path) -> Result<()>,
    reopen: bool,
) -> Result<()> {
    let root = root();
    let _root = pin(&root)?;
    let _debug = pin(&root.join("debug"))?;
    let server = root
        .join("debug")
        .join(format!("exa-server{}", std::env::consts::EXE_SUFFIX));
    let _binary = plain(&server, false)?;
    let _dir = pin(&dir)?;
    let ids = CLIENTS.map(|name| dir.join(format!("{name}.uuid")));
    let before = [read(&ids[0], 36)?, read(&ids[1], 36)?];
    ensure!(before[0] != before[1] && before.iter().all(|s| uuid(s)));
    let live = dir.join(if reopen { "reopen" } else { "live" });
    fs::create_dir(&live)?;
    let _live = pin(&live)?;
    let mut host = Host::start(&server, &live, &dir.join("world.bin"))?;
    let result = (|| -> Result<()> {
        if reopen {
            let prior = dir.join("live");
            let _prior = pin(&prior)?;
            ensure!(
                read(&prior.join("server.der"), 65536)? != read(&live.join("server.der"), 65536)?,
                "Restart reused a certificate"
            );
        }
        clients(&live, &host, entry)?;
        review(&live)
    })();
    let stopped = host.stop();
    let _world = lock(&dir.join("world.bin.lock"))?;
    for (path, id) in ids.iter().zip(before) {
        ensure!(read(path, 36)? == id);
    }
    result?;
    stopped?;
    let _alice = lock(&dir.join("alice.uuid.lock"))?;
    let _bob = lock(&dir.join("bob.uuid.lock"))?;
    eprintln!("Client pair stopped with three free locks and unchanged identities");
    Ok(())
}

pub(super) fn participate<T>(
    dir: PathBuf,
    play: fn(&mut Run, usize, &Path, &Path) -> Result<T>,
) -> Result<(PathBuf, T)> {
    participate_round(dir, play, false)
}

pub(super) fn participate_round<T>(
    dir: PathBuf,
    play: fn(&mut Run, usize, &Path, &Path) -> Result<T>,
    reopen: bool,
) -> Result<(PathBuf, T)> {
    let role = std::env::var("EXA_CONTEST_ROLE")?;
    let index = CLIENTS
        .iter()
        .position(|s| *s == role)
        .context("Unknown role")?;
    let _root = pin(&root())?;
    let _dir = pin(&dir)?;
    let live = dir.join(if reopen { "reopen" } else { "live" });
    let _live = pin(&live)?;
    let user = live.join(&role);
    fs::create_dir(&user)?;
    let _user = pin(&user)?;
    let path = dir.join(format!("{role}.uuid"));
    ensure!(uuid(&read(&path, 36)?));
    let cert = live.join("server.der");
    ensure!(!read(&cert, 65536)?.is_empty());
    let mut run = Host::connect_at(
        &std::env::var("EXA_CONTEST_ADDRESS")?,
        &cert,
        &user,
        &role,
        path,
    )?;
    let result = play(&mut run, index, &user, &live.join(CLIENTS[1 - index]));
    let shutdown = run.quit();
    let report = result?;
    shutdown?;
    Ok((user, report))
}
