//! One outstanding request per client. Keep draining stdout even while its peer is busy.
use anyhow::{Context, Result, ensure};
use serde_json::{Value, json};
use std::{
    env, fs,
    io::{BufRead, BufReader, Write},
    net::{SocketAddr, UdpSocket},
    path::{Path, PathBuf},
    process::{Child, Command, Stdio},
    sync::mpsc::{self, Receiver},
    thread,
    time::{Duration, Instant},
};

// Let the X server reserve a free display. Never trust the caller's DISPLAY.
pub struct Environment {
    xvfb: Child,
    display: String,
    binaries: PathBuf,
}

impl Environment {
    pub fn start(root: &Path, binaries: PathBuf) -> Result<Self> {
        ensure!(cfg!(target_os = "linux"), "This route requires Linux Xvfb");
        let mut xvfb = Command::new("Xvfb")
            .args([
                "-displayfd",
                "1",
                "-screen",
                "0",
                "1600x960x24",
                "-nolisten",
                "tcp",
                "-terminate",
            ])
            .stdin(Stdio::null())
            .stdout(Stdio::piped())
            .stderr(fs::File::create_new(root.join("Xvfb.stderr"))?)
            .spawn()
            .context("Start an isolated Xvfb")?;
        let stdout = xvfb.stdout.take().unwrap();
        let mut env = Self {
            xvfb,
            binaries,
            display: String::new(),
        };
        let (tx, rx) = mpsc::channel();
        thread::spawn(move || {
            let _ = tx.send(BufReader::new(stdout).lines().next());
        });
        let number: u16 = rx
            .recv_timeout(Duration::from_secs(10))?
            .context("Xvfb did not report a display")??
            .parse()?;
        env.display = format!(":{number}");
        println!("Isolated Xvfb {}", env.display);
        Ok(env)
    }
}

impl Drop for Environment {
    fn drop(&mut self) {
        // -terminate stops the server on the last client disconnect.
        for _ in 0..20 {
            if matches!(self.xvfb.try_wait(), Ok(Some(_))) {
                return;
            }
            thread::sleep(Duration::from_millis(25));
        }
        let _ = self.xvfb.kill();
        let _ = self.xvfb.wait();
    }
}

enum Role<'a> {
    Server(SocketAddr),
    Client(&'a str),
}

pub struct Process {
    child: Child,
    replies: Receiver<String>,
    id: u64,
    server: bool,
}

impl Environment {
    fn spawn(&self, root: &Path, role: Role<'_>) -> Result<Process> {
        let server = matches!(role, Role::Server(_));
        let name = if server { "exa-server" } else { "exa" };
        let exe = self.binaries.join(name);
        let mut cmd = Command::new(&exe);
        for (key, _) in env::vars_os() {
            if key.as_encoded_bytes().starts_with(b"EXA_") {
                cmd.env_remove(key);
            }
        }
        #[cfg(unix)]
        {
            use std::os::unix::fs::PermissionsExt;
            fs::set_permissions(root, fs::Permissions::from_mode(0o700))?;
        }
        for key in [
            "HOME",
            "XDG_RUNTIME_DIR",
            "XDG_DATA_HOME",
            "XDG_CONFIG_HOME",
            "XDG_CACHE_HOME",
            "TMPDIR",
        ] {
            cmd.env(key, root);
        }
        cmd.env_remove("DISPLAY")
            .env_remove("WAYLAND_DISPLAY")
            .env_remove("WAYLAND_SOCKET");
        match role {
            Role::Server(address) => {
                cmd.env("EXA_BIND", address.to_string())
                    .env("EXA_CERT_PATH", root.join("server.der"))
                    .env("EXA_SAVE_PATH", root.join("world3d.bin"))
                    .env("EXA_SHUTDOWN_ON_STDIN_CLOSE", "1")
                    .env("RUST_LOG", "exa_server=info");
            }
            Role::Client(display) => {
                cmd.env("DISPLAY", display)
                    .env("EXA_MCP", "1")
                    .env("EXA_MCP_ROOT", root);
            }
        }
        let mut output = fs::File::create_new(root.join(format!("{name}.stdout")))?;
        let mut child = cmd
            .stdin(Stdio::piped())
            .stdout(Stdio::piped())
            .stderr(fs::File::create_new(root.join(format!("{name}.stderr")))?)
            .spawn()
            .with_context(|| format!("Start {} (build with just mcp-test)", exe.display()))?;
        let stdout = child.stdout.take().unwrap();
        let (tx, replies) = mpsc::sync_channel(1);
        thread::spawn(move || {
            for line in BufReader::new(stdout).lines().map_while(Result::ok) {
                let _ = writeln!(output, "{line}");
                if (!server || line.contains("Server listening")) && tx.send(line).is_err() {
                    break;
                }
            }
        });
        Ok(Process {
            child,
            replies,
            id: 0,
            server,
        })
    }

    pub fn server(&self, root: &Path) -> Result<(Process, SocketAddr)> {
        let address = UdpSocket::bind("127.0.0.1:0")?.local_addr()?;
        let server = self.spawn(root, Role::Server(address))?;
        server
            .replies
            .recv_timeout(Duration::from_secs(60))
            .context("Server did not start")?;
        Ok((server, address))
    }

    pub fn client(&mut self, root: &Path) -> Result<Process> {
        ensure!(self.xvfb.try_wait()?.is_none(), "Xvfb stopped");
        let mut client = self.spawn(root, Role::Client(&self.display))?;
        let version = "2024-11-05";
        let init = client.rpc(
            "initialize",
            json!({
                "protocolVersion":version, "capabilities":{},
                "clientInfo":{"name":"exa-acceptance","version":"1"}
            }),
        )?;
        ensure!(
            init["protocolVersion"] == version,
            "Unsupported MCP version"
        );
        client.send(json!({"jsonrpc":"2.0","method":"notifications/initialized"}))?;
        let list = client.rpc("tools/list", json!({}))?;
        let tools = list["tools"].as_array().context("Missing MCP tools")?;
        for name in [
            "exa_wait",
            "exa_state",
            "exa_exit",
            "exa_connect",
            "exa_ui",
            "exa_window",
            "exa_render_stats",
            "exa_input",
            "exa_world",
            "exa_screenshot",
        ] {
            ensure!(
                tools.iter().any(|t| t["name"] == name),
                "Missing MCP tool {name}"
            );
        }
        Ok(client)
    }
}

impl Process {
    fn send(&mut self, request: Value) -> Result<()> {
        let stdin = self.child.stdin.as_mut().context("Closed stdin")?;
        writeln!(stdin, "{request}")?;
        stdin.flush()?;
        Ok(())
    }

    fn rpc(&mut self, method: &str, params: Value) -> Result<Value> {
        self.id += 1;
        self.send(json!({"jsonrpc":"2.0","id":self.id,"method":method,"params":params}))?;
        let line = self
            .replies
            .recv_timeout(Duration::from_secs(135))
            .with_context(|| format!("No response to {method} #{}", self.id))?;
        let mut reply: Value = serde_json::from_str(&line).context("Invalid MCP stdout")?;
        ensure!(
            reply["jsonrpc"] == "2.0"
                && reply["id"] == self.id
                && reply.get("result").is_some()
                && reply.get("error").is_none(),
            "Unexpected {method} response: {reply}"
        );
        Ok(reply["result"].take())
    }

    pub fn call(&mut self, name: &str, args: Value) -> Result<Value> {
        let mut result = self
            .rpc("tools/call", json!({"name":name,"arguments":args}))
            .with_context(|| format!("MCP {name} {args}"))?;
        ensure!(
            result["isError"] != true && result.get("structuredContent").is_some(),
            "{name} {args} failed: {result}"
        );
        Ok(result["structuredContent"].take())
    }

    pub fn online(&mut self) -> Result<Value> {
        self.call(
            "exa_wait",
            json!({"flow":"World","ready":true,"connected":true,
            "destination_ready":true,"timeout_ms":120000}),
        )
    }

    pub fn until(&mut self, condition: &str, ready: impl Fn(&Value) -> bool) -> Result<()> {
        let deadline = Instant::now() + Duration::from_secs(30);
        loop {
            let state = self.call("exa_wait", json!({"frames":1}))?;
            ensure!(
                state["connected"] == true && state["ready"] == true,
                "Lost connection waiting for {condition}"
            );
            if ready(&state) {
                return Ok(());
            }
            ensure!(
                Instant::now() < deadline,
                "Timed out waiting for {condition}"
            );
        }
    }

    pub fn close_world(&mut self) -> Result<()> {
        self.call("exa_world", json!({"action":"close"}))?;
        let home = self.call("exa_wait", json!({"flow":"Home","timeout_ms":120000}))?;
        ensure!(
            home["connected"] == false
                && home["local_running"] == false
                && home["local_error"] == false
                && home["shutdown_pending"] == false,
            "Incomplete world shutdown: {home}"
        );
        Ok(())
    }

    pub fn exit(mut self) -> Result<()> {
        self.call("exa_exit", json!({}))?;
        self.stop()
    }

    pub fn stop(&mut self) -> Result<()> {
        drop(self.child.stdin.take());
        let deadline = Instant::now() + Duration::from_secs(60);
        loop {
            if let Some(status) = self.child.try_wait()? {
                ensure!(
                    status.success(),
                    "Process {} exited with {status}",
                    self.child.id()
                );
                return Ok(());
            }
            ensure!(
                Instant::now() < deadline,
                "Process {} failed to stop",
                self.child.id()
            );
            thread::sleep(Duration::from_millis(25));
        }
    }
}

impl Drop for Process {
    fn drop(&mut self) {
        if self.server && self.child.stdin.is_some() {
            let _ = self.stop();
        }
        if !matches!(self.child.try_wait(), Ok(Some(_))) {
            let _ = self.child.kill();
            let _ = self.child.wait();
        }
    }
}
