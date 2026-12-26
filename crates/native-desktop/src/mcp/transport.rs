//! Stdio is owned by one worker. The event loop never waits for a client.
use super::tools;
use serde_json::{json, Value};
use std::{
    io::{self, BufRead, Write},
    sync::mpsc::{self, Receiver, Sender},
    thread,
};

pub(super) const PROTOCOL_VERSION: &str = "2024-11-05";
pub(super) type Outcome = Result<Value, String>;

pub(super) struct Call {
    pub name: String,
    pub args: Value,
    pub reply: Sender<Outcome>,
}

pub(super) enum Request {
    Tool(Call),
    Exit,
}

pub(super) fn start() -> io::Result<Receiver<Request>> {
    let (tx, rx) = mpsc::sync_channel(1);
    thread::Builder::new()
        .name("exa-mcp-stdio".into())
        .spawn(move || {
            let _ = serve(tools, |name, args| {
                let (reply, result) = mpsc::channel();
                tx.send(Request::Tool(Call { name, args, reply }))
                    .map_err(|_| "client closed")?;
                result.recv().map_err(|_| "client closed")?
            })
            .map(|()| tx.send(Request::Exit));
        })?;
    Ok(rx)
}

fn result(id: &Value, value: Value) -> Value {
    json!({"jsonrpc":"2.0","id":id,"result":value})
}

fn error(id: &Value, code: i64, message: &str) -> Value {
    json!({"jsonrpc":"2.0","id":id,"error":{"code":code,"message":message}})
}

fn metadata(method: &str, list: impl FnOnce() -> Value) -> Option<Value> {
    match method {
        "initialize" => Some(json!({
            "protocolVersion": PROTOCOL_VERSION,
            "capabilities": {"tools": {}},
            "serverInfo": {"name":"exa-local-acceptance", "version":env!("CARGO_PKG_VERSION")}
        })),
        "ping" => Some(json!({})),
        "tools/list" => Some(json!({"tools":list()})),
        _ => None,
    }
}

fn content(outcome: Outcome) -> Value {
    match outcome {
        Ok(value) => json!({
            "content":[{"type":"text","text":value.to_string()}],
            "structuredContent":value,"isError":false
        }),
        Err(message) => json!({"content":[{"type":"text","text":message}],"isError":true}),
    }
}

// Stdin closing alone must not close a running game. Only return success after
// sending a terminal tool reply, so a fast shutdown cannot lose the response.
fn serve(list: fn() -> Value, mut tool: impl FnMut(String, Value) -> Outcome) -> io::Result<()> {
    let stdin = io::stdin();
    let mut input = stdin.lock();
    let mut line = String::new();
    loop {
        line.clear();
        const LIMIT: u64 = 1 << 20;
        if std::io::Read::take(&mut input, LIMIT + 1).read_line(&mut line)? == 0 {
            return Err(io::ErrorKind::UnexpectedEof.into());
        }
        if line.len() as u64 > LIMIT {
            return Err(io::ErrorKind::InvalidData.into());
        }
        let mut done = false;
        let response = match serde_json::from_str::<Value>(&line) {
            Err(_) => error(&Value::Null, -32700, "invalid JSON"),
            Ok(request) if request["jsonrpc"] != "2.0" || !request["method"].is_string() => {
                error(&Value::Null, -32600, "invalid request")
            }
            Ok(mut request) => {
                let Some(id) = request.get("id").cloned() else {
                    continue;
                };
                let method = request["method"].as_str().expect("validated method");
                if let Some(value) = metadata(method, list) {
                    result(&id, value)
                } else if method == "tools/call" {
                    let mut params = request
                        .get_mut("params")
                        .map(Value::take)
                        .unwrap_or_default();
                    let name = params["name"].as_str().unwrap_or_default().to_owned();
                    let args = params
                        .get_mut("arguments")
                        .map(Value::take)
                        .unwrap_or_else(|| json!({}));
                    let terminal = matches!(name.as_str(), "exa_exit" | "exa_acceptance");
                    let outcome = if args.is_object() {
                        tool(name, args)
                    } else {
                        Err("arguments must be an object".into())
                    };
                    done = terminal && outcome.is_ok();
                    result(&id, content(outcome))
                } else {
                    error(&id, -32601, "method not found")
                }
            }
        };
        let mut out = io::stdout().lock();
        writeln!(out, "{response}")?;
        out.flush()?;
        if done {
            return Ok(());
        }
    }
}

// An isolated Windows run has a fixed build, destination and profile. Only its
// designated command may start the route, before the event loop is created.
#[cfg(feature = "window-check")]
pub(crate) fn authorize(profile: &'static str) -> anyhow::Result<()> {
    use anyhow::ensure;
    use std::{env, fs, time::Duration};
    let root = fs::canonicalize(env::var("EXA_MCP_ROOT")?)?;
    let out = std::path::PathBuf::from(env::var_os("EXA_R10_WINDOW_CHECK").unwrap_or_default());
    ensure!(
        env::var("EXA_MCP")? == "1"
            && root == env::current_dir()?.canonicalize()?
            && root.starts_with(fs::canonicalize(concat!(
                env!("CARGO_MANIFEST_DIR"),
                "/../../target"
            ))?)
            && out
                .parent()
                .is_some_and(|dir| dir.canonicalize().ok().as_ref() == Some(&root)),
        "invalid isolated MCP profile root"
    );
    let (tx, rx) = mpsc::channel();
    thread::Builder::new()
        .name("exa-mcp-profile".into())
        .spawn(move || {
            let outcome = serve(profile_tools, |name, args| {
                if name == "exa_acceptance" && args == json!({"profile":profile}) {
                    Ok(json!({"started":true,"profile":profile}))
                } else {
                    Err("command must match the isolated acceptance profile".into())
                }
            });
            let _ = tx.send(outcome);
        })?;
    rx.recv_timeout(Duration::from_secs(15))??;
    Ok(())
}

#[cfg(feature = "window-check")]
fn profile_tools() -> Value {
    json!([{
        "name":"exa_acceptance",
        "description":"Start the isolated native window route.",
        "inputSchema":{
            "type":"object", "properties":{"profile":{"type":"string"}},
            "required":["profile"], "additionalProperties":false
        }
    }])
}

#[cfg(test)]
#[test]
fn initialize_and_tools_list_have_mcp_shape() {
    let init = metadata("initialize", tools).unwrap();
    assert_eq!(init["protocolVersion"], PROTOCOL_VERSION);
    let list = metadata("tools/list", tools).unwrap();
    let tools = list["tools"].as_array().unwrap();
    for name in [
        "exa_state",
        "exa_input",
        "exa_world",
        "exa_screenshot",
        "exa_wait",
        "exa_ui",
        "exa_window",
        "exa_connect",
        "exa_render_stats",
        "exa_exit",
    ] {
        assert_eq!(tools.iter().filter(|tool| tool["name"] == name).count(), 1);
    }
}
