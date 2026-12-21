//! Run two independent native test executables and one standalone server.
mod route;

use super::*;
use std::{
    path::PathBuf,
    process::{Child, Command, Stdio},
    thread,
};

const CLIENTS: [&str; 2] = ["alice", "bob"];
const ENTRY: &str = "ui::world::tests::station::workshop::contest::cargo_participant";

fn root() -> PathBuf {
    Path::new(env!("CARGO_MANIFEST_DIR"))
        .parent()
        .unwrap()
        .join("target")
}

fn directory() -> Result<PathBuf> {
    Ok(root().join(format!("m9g-world-{}", number("EXA_CARGO_RUN")?)))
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

fn spawn(live: &Path, role: &str, address: &str) -> Result<Participant> {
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
            ENTRY,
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

#[derive(Clone, Debug)]
struct Report {
    player: u32,
    plank: bool,
    boarded: bool,
    driver: u32,
    parked: [f32; 3],
    revision: u64,
}

fn verify([a, b]: &[Report; 2]) -> Result<()> {
    ensure!(a.player != b.player && a.player != 0 && b.player != 0);
    ensure!(
        a.plank != b.plank && a.boarded != b.boarded,
        "Expected one winner per contest"
    );
    ensure!(a.driver == b.driver && a.driver == if a.boarded { a.player } else { b.player });
    ensure!(a.revision == b.revision && a.revision > 9);
    ensure!(
        a.parked[2] < 16.3
            && a.parked
                .iter()
                .zip(b.parked)
                .all(|(x, y)| (x - y).abs() < 0.01)
    );
    Ok(())
}

fn clients(live: &Path, host: &Host) -> Result<()> {
    let mut clients = [
        spawn(live, CLIENTS[0], host.address())?,
        spawn(live, CLIENTS[1], host.address())?,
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
        ensure!(Instant::now() < end, "Contest timed out");
        thread::sleep(Duration::from_millis(30));
    }
    let report = |name: &str| -> Result<Report> {
        let log = read(&live.join(format!("{name}.log")), 1 << 20)?;
        ensure!(
            std::str::from_utf8(&log)?.contains("test result: ok. 1 passed; 0 failed; 0 ignored;")
        );
        let (player, plank, boarded, driver, parked, revision) =
            serde_json::from_slice(&read(&live.join(name).join("report.json"), 1024)?)?;
        Ok(Report {
            player,
            plank,
            boarded,
            driver,
            parked,
            revision,
        })
    };
    let pair = [report(CLIENTS[0])?, report(CLIENTS[1])?];
    verify(&pair)?;
    eprintln!("Independent client reports {pair:?}");
    let winner = if pair[0].plank { 0 } else { 1 };
    fs::File::create_new(live.join(format!("{}-won-plank", CLIENTS[winner])))?;
    Ok(())
}

#[test]
#[ignore = "Requires a fresh EXA_CARGO_RUN and an isolated standalone server"]
fn cargo_race() -> Result<()> {
    let root = root();
    let _root = pin(&root)?;
    let _debug = pin(&root.join("debug"))?;
    let server = root
        .join("debug")
        .join(format!("exa-server{}", std::env::consts::EXE_SUFFIX));
    let _binary = plain(&server, false)?;
    let dir = directory()?;
    let _dir = pin(&dir)?;
    let ids = CLIENTS.map(|name| dir.join(format!("{name}.uuid")));
    let before = [read(&ids[0], 36)?, read(&ids[1], 36)?];
    ensure!(before[0] != before[1] && before.iter().all(|s| uuid(s)));
    let live = dir.join("live");
    fs::create_dir(&live)?;
    let _live = pin(&live)?;
    let mut host = Host::start(&server, &live, &dir.join("world.bin"))?;
    let result = clients(&live, &host);
    let stopped = host.stop();
    let _world = lock(&dir.join("world.bin.lock"))?;
    for (path, id) in ids.iter().zip(before) {
        ensure!(read(path, 36)? == id);
    }
    result?;
    stopped?;
    let _alice = lock(&dir.join("alice.uuid.lock"))?;
    let _bob = lock(&dir.join("bob.uuid.lock"))?;
    eprintln!("Cargo contest stopped with three free locks and unchanged identities");
    Ok(())
}

#[test]
#[ignore = "Only invoked by cargo_race in an isolated child process"]
fn cargo_participant() -> Result<()> {
    let role = std::env::var("EXA_CONTEST_ROLE")?;
    let index = CLIENTS
        .iter()
        .position(|s| *s == role)
        .context("Unknown role")?;
    let _root = pin(&root())?;
    let dir = directory()?;
    let _dir = pin(&dir)?;
    let live = dir.join("live");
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
    let result = route::play(&mut run, index, &user, &live.join(CLIENTS[1 - index]));
    let shutdown = run.quit();
    let report = result?;
    shutdown?;
    serde_json::to_writer(
        fs::File::create_new(user.join("report.json"))?,
        &(
            report.player,
            report.plank,
            report.boarded,
            report.driver,
            report.parked,
            report.revision,
        ),
    )?;
    Ok(())
}

#[test]
fn independently_observed_awards_must_agree() -> Result<()> {
    let a = Report {
        player: 1,
        plank: true,
        boarded: false,
        driver: 2,
        revision: 14,
        parked: [16.5, 7., 15.],
    };
    let b = Report {
        player: 2,
        plank: false,
        boarded: true,
        ..a.clone()
    };
    verify(&[a.clone(), b.clone()])?;
    for bad in [
        Report {
            plank: true,
            ..b.clone()
        },
        Report {
            boarded: false,
            ..b.clone()
        },
        Report {
            player: 1,
            ..b.clone()
        },
        Report {
            revision: 13,
            ..b.clone()
        },
        Report {
            parked: [16.5, 7., 15.02],
            ..b.clone()
        },
        Report { driver: 1, ..b },
    ] {
        ensure!(verify(&[a.clone(), bad]).is_err());
    }
    Ok(())
}
