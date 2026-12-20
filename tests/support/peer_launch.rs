//! These windows must be children of two separately pumped, invisible parents.
//! The host harness samples foreground ownership for the entire Cargo invocation.
use anyhow::{Context, Result};
use std::{
    env, fs,
    net::UdpSocket,
    path::{Path, PathBuf},
    process::{Child, Command, Stdio},
    thread,
    time::{Duration, Instant},
};

struct Process {
    child: Child,
    name: String,
    done: bool,
}

impl Process {
    fn start(mut command: Command, dir: &Path, name: String) -> Result<Self> {
        let output = fs::File::create(dir.join(format!("{name}.console")))?;
        #[cfg(windows)]
        {
            use std::os::windows::process::CommandExt;
            command.creation_flags(0x08000000); // CREATE_NO_WINDOW
        }
        let child = command
            .current_dir(dir)
            .stdout(output.try_clone()?)
            .stderr(output)
            .spawn()?;
        let process = Self {
            child,
            name,
            done: false,
        };
        println!("START {} pid={}", process.name, process.child.id());
        fs::write(
            dir.join(format!("{}.pid", process.name)),
            process.child.id().to_string(),
        )?;
        Ok(process)
    }

    fn finished(&mut self) -> Result<bool> {
        if !self.done {
            if let Some(status) = self.child.try_wait()? {
                self.done = true;
                println!("EXIT {} {status}", self.name);
                anyhow::ensure!(status.success(), "{}: {status}", self.name);
            }
        }
        Ok(self.done)
    }
}

impl Drop for Process {
    fn drop(&mut self) {
        if !self.done {
            let _ = self.child.kill();
            eprintln!("cleanup {} {:?}", self.name, self.child.wait());
        }
    }
}

fn until(seconds: u64, step: &str, mut ready: impl FnMut() -> Result<bool>) -> Result<()> {
    let deadline = Instant::now() + Duration::from_secs(seconds);
    while !ready()? {
        anyhow::ensure!(Instant::now() < deadline, "timeout: {step}");
        thread::sleep(Duration::from_millis(40));
    }
    Ok(())
}

pub(super) struct Suite {
    pub prefix: &'static str,
    pub script: &'static str,
    pub roles: [&'static str; 2],
    pub save: &'static str,
}

pub(super) fn run(root: &Path, dir: &Path, phase: &str, suite: Suite) -> Result<()> {
    let prefix = suite.prefix;
    let pass = format!("{}_RESULT=PASS", suite.script.to_ascii_uppercase());
    let godot = PathBuf::from(env::var_os("GODOT_BIN").context("set GODOT_BIN")?);
    let server = root.join("target/debug/exa-server.exe");
    anyhow::ensure!(
        godot.is_absolute() && godot.is_file() && server.is_file(),
        "missing Godot or server executable"
    );
    let parents = [
        env::var(format!("EXA_{prefix}_WID_1"))?.parse::<u64>()?,
        env::var(format!("EXA_{prefix}_WID_2"))?.parse::<u64>()?,
    ];
    anyhow::ensure!(
        parents[0] != parents[1] && !parents.contains(&0),
        "need two hidden parent windows"
    );
    let address = UdpSocket::bind("127.0.0.1:0")?.local_addr()?.to_string();
    let cert = dir.join(format!("{phase}.der"));
    let save = dir.join(suite.save);
    anyhow::ensure!(save.is_file() && !cert.try_exists()?, "not a fresh round");
    println!(
        "ROUND {phase} server={} address={address} godot={} parents={parents:?}",
        server.display(),
        godot.display()
    );
    let mut command = Command::new(server);
    command
        .env("EXA_BIND", &address)
        .env("EXA_GAME_MODE", "survival")
        .env("EXA_CERT_PATH", &cert)
        .env("EXA_SAVE_PATH", &save)
        .env("EXA_SHUTDOWN_ON_STDIN_CLOSE", "1")
        .env("EXA_RUN_SECONDS", "360")
        .stdin(Stdio::piped());
    let mut host = Process::start(command, dir, format!("{phase}-server"))?;
    until(45, "TLS certificate", || {
        anyhow::ensure!(!host.finished()?, "host exited during startup");
        Ok(cert.is_file() && cert.metadata()?.len() > 0)
    })?;
    if phase == "reopen" {
        anyhow::ensure!(fs::read(&cert)? != fs::read(dir.join("live.der"))?);
    }
    let mut peers = Vec::new();
    for (role, wid) in suite.roles.into_iter().zip(parents) {
        let name = format!("{phase}-{role}");
        let home = dir.join(format!("user-{name}"));
        fs::create_dir(&home)?;
        let mut cmd = Command::new(&godot);
        for key in [
            "HOME",
            "USERPROFILE",
            "APPDATA",
            "LOCALAPPDATA",
            "TEMP",
            "TMP",
            "DOTNET_CLI_HOME",
            "XDG_CACHE_HOME",
            "XDG_CONFIG_HOME",
            "XDG_DATA_HOME",
        ] {
            cmd.env(key, &home);
        }
        cmd.env(format!("EXA_{prefix}_ROLE"), role)
            .env(format!("EXA_{prefix}_PHASE"), phase)
            .env("EXA_TEST_ADDRESS", &address)
            .env("EXA_AUDIT_PARENT", wid.to_string())
            .env("EXA_IDENTITY_PATH", dir.join(format!("{role}.uuid")))
            .env("EXA_SETTINGS_PATH", home.join("settings.cfg"))
            .env("EXA_COLUMN_DESIGN_PATH", home.join("design.bin"))
            .env("EXA_CERT_PATH", &cert)
            .env("EXA_SAVE_PATH", &save)
            .arg("--path")
            .arg(root.join("godot"))
            .arg("--log-file")
            .arg(dir.join(format!("{name}.log")))
            .args([
                "--windowed",
                "--resolution",
                "1280x800",
                "--wid",
                &wid.to_string(),
                "--position",
                "0,0",
                "--rendering-method",
                "forward_plus",
                "--rendering-driver",
                "vulkan",
                "--audio-driver",
                "Dummy",
                "--max-fps",
                "60",
                "--script",
                &format!("res://tests/{}.gd", suite.script),
            ])
            .stdin(Stdio::null());
        peers.push(Process::start(cmd, dir, name)?);
    }
    until(270, "both peers", || {
        anyhow::ensure!(!host.finished()?, "host exited before clients");
        let mut done = true;
        for peer in &mut peers {
            done &= peer.finished()?;
        }
        Ok(done)
    })?;
    drop(host.child.stdin.take());
    until(40, "server flush", || host.finished())?;
    let [one, two] = suite.roles;
    for suffix in [
        "server.console".to_owned(),
        format!("{one}.console"),
        format!("{two}.console"),
        format!("{one}.log"),
        format!("{two}.log"),
    ] {
        let file = format!("{phase}-{suffix}");
        let log = fs::read_to_string(dir.join(&file))?;
        anyhow::ensure!(
            ![
                "ERROR:",
                "SCRIPT ERROR",
                "panicked at",
                " ERROR ",
                "DEVICE_LOST"
            ]
            .iter()
            .any(|s| log.contains(s)),
            "inspect {file}"
        );
        if suffix.ends_with(".log") {
            anyhow::ensure!(
                log.matches(&pass).count() == 1 && log.contains("renderer=forward_plus"),
                "incomplete graphical run in {file}"
            );
        }
    }
    Ok(())
}
