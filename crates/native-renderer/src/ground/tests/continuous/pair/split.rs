//! Two independent test processes run native controllers against the standalone server.
use super::*;
use std::{
    env,
    net::{SocketAddrV4, UdpSocket},
    process::{Child, Command, Stdio},
};

const ROLE: &str = "EXA_PICKUP_PARTICIPANT";
const ENTRY: &str = "ground::tests::continuous::pair::split::independent_clients";

fn wait_for(label: &str, mut ready: impl FnMut() -> Result<bool>) -> Result<()> {
    let deadline = Instant::now() + Duration::from_secs(60);
    while !ready()? {
        ensure!(Instant::now() < deadline, "Timeout waiting for {label}");
        thread::sleep(Duration::from_millis(3));
    }
    Ok(())
}

fn signal(dir: &Path, name: &str) -> Result<()> {
    fs::File::create_new(dir.join(name))?;
    Ok(())
}

fn barrier(dir: &Path, role: usize, name: &str) -> Result<()> {
    signal(&dir.join(NAMES[role]), name)?;
    let peer = dir.join(NAMES[1 - role]).join(name);
    wait_for(name, || Ok(peer.try_exists()?))?;
    ensure!(fs::symlink_metadata(peer)?.is_file());
    Ok(())
}

fn collect(client: &mut Client, dir: &Path, role: usize) -> Result<()> {
    client.capture()?;
    let mut claims = [0u8; LIMIT];
    let mut taken = 0;
    for round in 0..=32 {
        let goal = if round == 0 {
            1
        } else {
            (taken + 2).min(LIMIT)
        };
        if taken == LIMIT - 1 {
            client.check_last()?;
        }
        barrier(dir, role, &format!("round-{round}"))?;
        let staggered = round % 4 == 2;
        let mut seq = client.game.frame().world.last_ack();
        if role == 0 || (round > 0 && !staggered) {
            seq = client.press()?;
        }
        // Both clients must publish the first deletion before Bob can submit the second.
        if staggered {
            wait_for("first deletion", || client.poll(taken + 1, seq))?;
            let mut expected = client.bag.clone();
            if role == 0 {
                award(&mut expected, MIXED.keys()[taken % 4])?;
            }
            ensure!(client.game.frame().world.inventory == expected);
            barrier(dir, role, &format!("split-{round}"))?;
            if role == 1 {
                seq = client.press()?;
            }
        }
        // Occasionally let both updates arrive before the second client polls.
        if role == 1 && round % 4 == 1 {
            thread::sleep(Duration::from_millis(90));
        }
        wait_for("pickup confirmation", || client.poll(goal, seq))?;
        let mut won = None;
        for i in taken..goal {
            let mut expected = client.bag.clone();
            award(&mut expected, MIXED.keys()[i % 4])?;
            if client.game.frame().world.inventory == expected {
                ensure!(won.replace(i).is_none());
            }
        }
        if round == 0 {
            ensure!(won.is_some() == (role == 0));
        } else if staggered {
            ensure!(won == Some(taken + role));
        } else if goal - taken == 2 {
            ensure!(won.is_some());
        }
        if let Some(i) = won {
            award(&mut client.bag, MIXED.keys()[i % 4])?;
            claims[i] = 1;
        }
        ensure!(client.bag == client.game.frame().world.inventory);
        eprintln!("Round {round}, seq {seq}, taken {goal}, awarded {won:?}");
        taken = goal;
    }
    ensure!(taken == LIMIT && client.patches == LIMIT && client.sync(taken)?);
    ensure!(client.combined <= 23 && client.times.len() == LIMIT - client.combined);
    MIXED.rows(&client.game.frame(), &client.ground, taken)?;
    fs::File::create_new(dir.join(NAMES[role]).join("claims.bin"))?.write_all(&claims)?;
    eprintln!(
        "Patches {}, double updates {}",
        client.patches, client.combined
    );
    Ok(())
}

fn participate(name: &str) -> Result<()> {
    let role = NAMES
        .iter()
        .position(|n| *n == name)
        .context("Invalid participant")?;
    let dir = location()?;
    ensure!(
        dir.canonicalize()? == env::current_dir()?.canonicalize()? && dir.join("started").is_file()
    );
    let mut client = Client::open(&dir, name)?;
    for (phase, count) in [("first", 0), ("restart", LIMIT)] {
        let result = (|| -> Result<()> {
            wait_for(phase, || {
                Ok(dir.join(format!("{phase}.ready")).try_exists()?)
            })?;
            let address = fs::read_to_string(dir.join(format!("{phase}.addr")))?;
            let socket = address.parse::<SocketAddrV4>()?;
            ensure!(socket.ip().is_loopback() && socket.port() != 0);
            client.login(&address, &dir.join(format!("{phase}.der")), name, count)?;
            wait_for("peer visibility", || client.sync(count))?;
            let w = client.game.frame().world;
            let ids: Vec<_> = w
                .actors
                .iter()
                .filter(|a| a.kind == 0)
                .map(|a| a.id)
                .collect();
            ensure!(ids.len() == 2 && ids.contains(&w.player_id) && ids[0] != ids[1]);
            eprintln!("{phase} visible {ids:?}, local {}", w.player_id);
            if count == 0 {
                collect(&mut client, &dir, role)?;
            }
            barrier(&dir, role, phase)
        })();
        let closed = stop(
            &mut client.game,
            &mut client.ground,
            count != 0 || result.is_err(),
        );
        result?;
        closed?;
        ensure!(fs::read(&client.identity)? == client.original);
        signal(&dir.join(name), &format!("{phase}.closed"))?;
    }
    Ok(())
}

fn merge(a: &[u8], b: &[u8]) -> Result<Vec<u8>> {
    ensure!(a.len() == LIMIT && b.len() == LIMIT);
    let mut owners = Vec::new();
    for (&left, &right) in a.iter().zip(b) {
        ensure!(
            matches!((left, right), (0, 1) | (1, 0)),
            "Expected one claimant"
        );
        owners.push(right);
    }
    ensure!(
        owners[0] == 0
            && owners[1..63]
                .as_chunks::<2>()
                .0
                .iter()
                .all(|v| v[0] != v[1])
    );
    Ok(owners)
}

#[test]
fn require_one_claim_per_item_and_one_per_participant_in_double_rounds() -> Result<()> {
    let a: Vec<_> = (0..LIMIT).map(|i| u8::from(i % 2 == 0)).collect();
    let mut b: Vec<_> = a.iter().map(|i| 1 - i).collect();
    ensure!(merge(&a, &b)? == b);
    ensure!(merge(&a, &b[1..]).is_err() && merge(&b, &a).is_err());
    for (i, wrong) in [(0, 1), (1, 0), (63, 2)] {
        let original = b[i];
        b[i] = wrong;
        ensure!(merge(&a, &b).is_err());
        b[i] = original;
    }
    let mut duplicate = a;
    duplicate[1] = 1;
    b[1] = 0;
    ensure!(merge(&duplicate, &b).is_err());
    Ok(())
}

struct Process(Child);

impl Drop for Process {
    fn drop(&mut self) {
        if !matches!(self.0.try_wait(), Ok(Some(_))) {
            let _ = self.0.kill();
            let _ = self.0.wait();
        }
    }
}

fn command(exe: &Path, dir: &Path, label: &str) -> Result<Command> {
    let log = fs::File::create_new(dir.join(format!("{label}.log")))?;
    let mut command = Command::new(exe);
    #[cfg(windows)]
    {
        use std::os::windows::process::CommandExt;
        command.creation_flags(0x08000000);
    }
    for (key, _) in env::vars_os() {
        let k = key.to_string_lossy().to_ascii_uppercase();
        if k.starts_with("EXA_") || k.starts_with("CDDA_") {
            command.env_remove(key);
        }
    }
    command
        .current_dir(dir)
        .stdout(log.try_clone()?)
        .stderr(log);
    Ok(command)
}

fn server(exe: &Path, dir: &Path, phase: &str) -> Result<(Process, SocketAddrV4)> {
    let addr = UdpSocket::bind("127.0.0.1:0")?.local_addr()?.to_string();
    let cert = dir.join(format!("{phase}.der"));
    ensure!(!cert.try_exists()?);
    let mut child = Process(
        command(exe, dir, phase)?
            .env("EXA_SAVE_PATH", dir.join("world.bin"))
            .env("EXA_CERT_PATH", &cert)
            .env("EXA_BIND", &addr)
            .env("EXA_GAME_MODE", "sandbox")
            .env("EXA_SHUTDOWN_ON_STDIN_CLOSE", "1")
            .env("EXA_RUN_SECONDS", "150")
            .env("RUST_LOG", "error")
            .stdin(Stdio::piped())
            .spawn()?,
    );
    eprintln!("{phase} server PID {}, address {addr}", child.0.id());
    wait_for("certificate", || {
        ensure!(
            child.0.try_wait()?.is_none(),
            "Server exited during startup"
        );
        Ok(cert.try_exists()? && cert.metadata()?.len() > 0)
    })?;
    fs::File::create_new(dir.join(format!("{phase}.addr")))?.write_all(addr.as_bytes())?;
    signal(dir, &format!("{phase}.ready"))?;
    Ok((child, addr.parse()?))
}

fn test_client(dir: &Path, name: &str) -> Result<Process> {
    let child = command(&env::current_exe()?, dir, name)?
        .env("EXA_PICKUP_RUN", env::var("EXA_PICKUP_RUN")?)
        .env(ROLE, name)
        .stdin(Stdio::null())
        .args([
            "--ignored",
            "--exact",
            ENTRY,
            "--test-threads=1",
            "--nocapture",
        ])
        .spawn()?;
    eprintln!("{name} PID {}", child.id());
    Ok(Process(child))
}

fn run(dir: &Path) -> Result<()> {
    let target = dir.parent().unwrap().canonicalize()?;
    let binary = env::current_exe()?.canonicalize()?;
    let release = binary
        .ancestors()
        .find(|p| p.ends_with("release"))
        .context("Use a release build")?;
    ensure!(release.starts_with(&target));
    let exe = release.join(format!("exa-server{}", env::consts::EXE_SUFFIX));
    ensure!(fs::symlink_metadata(&exe)?.is_file());
    let mut clients = [test_client(dir, NAMES[0])?, test_client(dir, NAMES[1])?];
    for phase in ["first", "restart"] {
        let (mut host, address) = server(&exe, dir, phase)?;
        let outcome = wait_for("closed clients", || {
            let mut done = true;
            for (name, child) in NAMES.into_iter().zip(&mut clients) {
                if let Some(status) = child.0.try_wait()? {
                    ensure!(
                        status.success() && phase == "restart",
                        "Client {name} exited early or failed"
                    );
                }
                done &= dir
                    .join(name)
                    .join(format!("{phase}.closed"))
                    .try_exists()?;
            }
            Ok(done)
        });
        drop(host.0.stdin.take());
        wait_for("authority shutdown", || {
            let Some(status) = host.0.try_wait()? else {
                return Ok(false);
            };
            ensure!(status.success(), "Server failed");
            Ok(true)
        })?;
        let _socket = UdpSocket::bind(address)?;
        outcome?;
        stopped(dir, phase == "restart")?;
        let read = |name: &str, file: &str| fs::read(dir.join(name).join(file));
        ensure!(read("alice", "client.uuid")? != read("bob", "client.uuid")?);
        if phase == "first" {
            let a = read("alice", "claims.bin")?;
            let b = read("bob", "claims.bin")?;
            let owners = merge(&a, &b)?;
            fs::File::create_new(dir.join("owners.bin"))?.write_all(&owners)?;
            eprintln!(
                "Awards: Alice {}, Bob {}",
                a.iter().sum::<u8>(),
                b.iter().sum::<u8>()
            );
        }
    }
    for (name, child) in NAMES.into_iter().zip(&mut clients) {
        wait_for("client exit", || {
            let Some(status) = child.0.try_wait()? else {
                return Ok(false);
            };
            ensure!(status.success());
            Ok(true)
        })?;
        let log = fs::read_to_string(dir.join(format!("{name}.log")))?;
        ensure!(log.contains("test result: ok. 1 passed; 0 failed; 0 ignored;"));
    }
    ensure!(fs::read(dir.join("first.der"))? != fs::read(dir.join("restart.der"))?);
    signal(dir, "reopened")
}

#[test]
#[ignore = "Requires seed_mixed and an adjacent release server in the local target tree"]
fn independent_clients() -> Result<()> {
    if let Some(name) = env::var_os(ROLE) {
        return participate(name.to_str().context("Invalid role")?);
    }
    run(&directory()?)
}
