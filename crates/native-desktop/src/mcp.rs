//! Small local-only MCP bridge for acceptance and automated play.
//!
//! The bridge deliberately uses stdio JSON-RPC and a main-thread mailbox. It has
//! no network listener and never mutates the authoritative server directly.

use crate::{controls::Controls, controls::SystemPointer};
use exa_native_client::{
    input::{Button, Direction, Edge, Event, Key, Modifiers},
    Destination, GameMode,
};
use serde_json::{json, Value};
use std::{
    env, fs,
    io::{self, BufRead, Write},
    path::{Path, PathBuf},
    sync::mpsc::{self, Receiver, Sender},
    thread,
    time::{Duration, Instant},
};

const PROTOCOL_VERSION: &str = "2024-11-05";

pub struct Bridge {
    rx: Receiver<Call>,
    root: PathBuf,
}

pub struct PendingScreenshot {
    pub path: PathBuf,
    pub deadline: Instant,
}

pub(crate) struct Call {
    pub(crate) id: Option<Value>,
    pub(crate) method: String,
    pub(crate) params: Value,
    pub(crate) reply: Option<Sender<Value>>,
}

impl Bridge {
    pub fn from_process() -> io::Result<Option<Self>> {
        if env::var("EXA_MCP").as_deref() != Ok("1") {
            return Ok(None);
        }
        let root = env::var_os("EXA_MCP_ROOT")
            .map(PathBuf::from)
            .ok_or_else(|| {
                io::Error::new(io::ErrorKind::InvalidInput, "EXA_MCP_ROOT is required")
            })?;
        let cwd = env::current_dir()?;
        let target = cwd.join("target").canonicalize()?;
        fs::create_dir_all(&root)?;
        let root = root.canonicalize()?;
        if !root.starts_with(&target) {
            return Err(io::Error::new(
                io::ErrorKind::PermissionDenied,
                "EXA_MCP_ROOT must be under the current worktree target directory",
            ));
        }
        if env::var_os("EXA_SETTINGS_PATH").is_none() {
            env::set_var("EXA_SETTINGS_PATH", root.join("settings.json"));
        }
        if env::var_os("EXA_IDENTITY_PATH").is_none() {
            env::set_var("EXA_IDENTITY_PATH", root.join("client.uuid"));
        }
        let (tx, rx) = mpsc::channel();
        thread::Builder::new()
            .name("exa-mcp-stdio".into())
            .spawn(move || read_stdio(tx))
            .map_err(|e| io::Error::other(format!("start MCP stdio thread: {e}")))?;
        Ok(Some(Self { rx, root }))
    }

    pub fn root(&self) -> &Path {
        &self.root
    }

    pub fn next(&self) -> Option<Call> {
        self.rx.try_recv().ok()
    }

    pub fn reply(call: Call, result: Value) {
        if let Some(reply) = call.reply {
            let _ = reply.send(result);
        }
    }

    pub fn result(id: Option<Value>, result: Value) -> Value {
        json!({"jsonrpc":"2.0", "id":id, "result":result})
    }

    pub fn error(id: Option<Value>, code: i64, message: impl Into<String>) -> Value {
        json!({"jsonrpc":"2.0", "id":id, "error":{"code":code,"message":message.into()}})
    }

    pub fn tool_result(value: Value) -> Value {
        json!({
            "content": [{"type":"text", "text": serde_json::to_string(&value).unwrap_or_else(|_| "{}".into())}],
            "structuredContent": value,
            "isError": false
        })
    }

    pub fn tool_error(message: impl Into<String>) -> Value {
        let message = message.into();
        json!({"content":[{"type":"text","text":message}],"isError":true})
    }

    pub fn handle(
        &self,
        call: &Call,
        controls: &mut Controls,
        pointer: &SystemPointer<'_>,
        pending: &mut Option<PendingScreenshot>,
    ) -> Option<Value> {
        if let Some(response) = protocol_call(call) {
            return response;
        }
        match call.method.as_str() {
            "tools/call" => Some(Self::result(
                call.id.clone(),
                self.call_tool(
                    call.params.get("name").and_then(Value::as_str),
                    call.params.get("arguments").unwrap_or(&Value::Null),
                    controls,
                    pointer,
                    pending,
                ),
            )),
            _ => Some(Self::error(call.id.clone(), -32601, "method not found")),
        }
    }

    fn call_tool(
        &self,
        name: Option<&str>,
        args: &Value,
        controls: &mut Controls,
        pointer: &SystemPointer<'_>,
        pending: &mut Option<PendingScreenshot>,
    ) -> Value {
        let result = match name.unwrap_or_default() {
            "exa_state" => Ok(state(controls)),
            "exa_input" => input(args, controls, pointer),
            "exa_world" => world(args, controls, pointer, &self.root),
            "exa_screenshot" => screenshot(args, pending, &self.root),
            unknown => Err(format!("unknown tool {unknown}")),
        };
        match result {
            Ok(value) => Self::tool_result(value),
            Err(error) => Self::tool_error(error),
        }
    }
}

fn protocol_call(call: &Call) -> Option<Option<Value>> {
    Some(match call.method.as_str() {
        "initialize" => Some(Bridge::result(
            call.id.clone(),
            json!({
                "protocolVersion": PROTOCOL_VERSION,
                "capabilities": {"tools": {}},
                "serverInfo": {"name":"exa-local-acceptance", "version":env!("CARGO_PKG_VERSION")}
            }),
        )),
        "notifications/initialized" => None,
        "ping" => Some(Bridge::result(call.id.clone(), json!({}))),
        "tools/list" => Some(Bridge::result(call.id.clone(), json!({"tools": tools()}))),
        _ => return None,
    })
}

fn read_stdio(tx: Sender<Call>) {
    let stdin = io::stdin();
    for line in stdin.lock().lines() {
        let Ok(line) = line else { break };
        let Ok(value) = serde_json::from_str::<Value>(&line) else {
            let _ = writeln!(
                io::stdout(),
                "{}",
                Bridge::error(None, -32700, "invalid JSON")
            );
            let _ = io::stdout().flush();
            continue;
        };
        let id = value.get("id").cloned();
        let method = value
            .get("method")
            .and_then(Value::as_str)
            .unwrap_or_default()
            .to_owned();
        let params = value.get("params").cloned().unwrap_or(Value::Null);
        let (reply_tx, reply_rx) = mpsc::channel();
        let call = Call {
            id: id.clone(),
            method,
            params,
            reply: id.as_ref().map(|_| reply_tx),
        };
        if tx.send(call).is_err() {
            break;
        }
        if id.is_some() {
            if let Ok(response) = reply_rx.recv() {
                let _ = serde_json::to_writer(&mut io::stdout(), &response);
                let _ = writeln!(io::stdout());
                let _ = io::stdout().flush();
            }
        }
    }
}

fn tools() -> Value {
    json!([
        {
            "name":"exa_state",
            "description":"Read the current local client state, player position, survival values and inventory.",
            "inputSchema":{"type":"object","additionalProperties":false}
        },
        {
            "name":"exa_input",
            "description":"Send virtual key, mouse button, motion or wheel events through the client input path.",
            "inputSchema":{"type":"object","properties":{"events":{"type":"array","items":{"type":"object"}}},"required":["events"],"additionalProperties":false}
        },
        {
            "name":"exa_world",
            "description":"Open or close a sandbox or survival world under EXA_MCP_ROOT.",
            "inputSchema":{"type":"object","properties":{"action":{"type":"string","enum":["open","close"]},"mode":{"type":"string","enum":["sandbox","survival","demo"]},"save":{"type":"string"},"name":{"type":"string"}},"required":["action"],"additionalProperties":false}
        },
        {
            "name":"exa_screenshot",
            "description":"Capture the next ready client frame to a PNG under EXA_MCP_ROOT.",
            "inputSchema":{"type":"object","properties":{"path":{"type":"string"}},"additionalProperties":false}
        }
    ])
}

fn state(controls: &Controls) -> Value {
    let frame = controls.game.frame();
    let model = frame.world;
    json!({
        "flow": format!("{:?}", frame.flow),
        "status": frame.status,
        "connected": frame.connected,
        "demo": frame.demo,
        "local_running": frame.local_running,
        "shutdown_pending": frame.shutdown_pending,
        "local_error": frame.local_error,
        "generation": frame.generation,
        "ready": model.ready,
        "dead": model.dead(),
        "life_generation": model.survival.as_ref().map_or(0, |s| s.life.generation),
        "position": frame.render_position,
        "rotation": frame.rotation,
        "hp": model.hp,
        "selected_slot": model.inventory.selected,
        "inventory_revision": model.inventory.revision,
        "inventory": serde_json::to_value(&model.inventory).unwrap_or(Value::Null),
        "survival": model.survival.as_deref().and_then(|s| serde_json::to_value(s).ok()),
        "actors": model.actors.len(),
        "ground_items": model.items.len(),
        "pending_inputs": model.pending.len(),
        "terrain_revision": model.revision,
        "capture": format!("{:?}", controls.game.capture()),
    })
}

fn input(
    args: &Value,
    controls: &mut Controls,
    pointer: &SystemPointer<'_>,
) -> Result<Value, String> {
    let events = args
        .get("events")
        .and_then(Value::as_array)
        .ok_or_else(|| "events must be an array".to_owned())?;
    let mut handled = 0_u32;
    for event in events {
        let event = parse_event(event)?;
        if controls.mcp_event(event, pointer) {
            handled += 1;
        }
    }
    Ok(json!({"accepted":events.len(),"handled":handled,"state":state(controls)}))
}

fn parse_event(value: &Value) -> Result<Event<'_>, String> {
    let kind = value
        .get("type")
        .and_then(Value::as_str)
        .unwrap_or_default();
    match kind {
        "key" => {
            let key = parse_key(value.get("key").and_then(Value::as_str).unwrap_or_default())?;
            let edge = parse_edge(value.get("edge").and_then(Value::as_str).unwrap_or("press"))?;
            let modifiers = value
                .get("modifiers")
                .map(parse_modifiers)
                .unwrap_or_default();
            Ok(Event::Key {
                physical: key,
                logical: key,
                edge,
                modifiers,
            })
        }
        "button" => {
            let button = match value
                .get("button")
                .and_then(Value::as_str)
                .unwrap_or("left")
            {
                "left" => Button::Left,
                "right" => Button::Right,
                other => return Err(format!("unknown button {other}")),
            };
            Ok(Event::Button(
                button,
                parse_edge(value.get("edge").and_then(Value::as_str).unwrap_or("press"))?,
            ))
        }
        "motion" => Ok(Event::Motion {
            dx: value
                .get("dx")
                .and_then(Value::as_f64)
                .ok_or_else(|| "motion.dx is required".to_owned())?,
            dy: value
                .get("dy")
                .and_then(Value::as_f64)
                .ok_or_else(|| "motion.dy is required".to_owned())?,
        }),
        "wheel" => Ok(Event::Wheel(
            value
                .get("lines")
                .and_then(Value::as_f64)
                .ok_or_else(|| "wheel.lines is required".to_owned())?,
        )),
        "text" => Ok(Event::Text(
            value
                .get("text")
                .and_then(Value::as_str)
                .unwrap_or_default(),
        )),
        other => Err(format!("unknown input event {other}")),
    }
}

fn parse_edge(value: &str) -> Result<Edge, String> {
    match value {
        "press" | "down" => Ok(Edge::Press),
        "release" | "up" => Ok(Edge::Release),
        "repeat" => Ok(Edge::Repeat),
        other => Err(format!("unknown edge {other}")),
    }
}

fn parse_modifiers(value: &Value) -> Modifiers {
    Modifiers {
        shift: value.get("shift").and_then(Value::as_bool).unwrap_or(false),
        ctrl: value.get("ctrl").and_then(Value::as_bool).unwrap_or(false),
        alt: value.get("alt").and_then(Value::as_bool).unwrap_or(false),
        meta: value.get("meta").and_then(Value::as_bool).unwrap_or(false),
    }
}

fn parse_key(value: &str) -> Result<Key, String> {
    let key = match value.to_ascii_lowercase().as_str() {
        "w" => Key::W,
        "a" => Key::A,
        "s" => Key::S,
        "d" => Key::D,
        "f" => Key::F,
        "g" => Key::G,
        "e" => Key::E,
        "r" => Key::R,
        "p" => Key::P,
        "b" => Key::B,
        "j" => Key::J,
        "u" => Key::U,
        "h" => Key::H,
        "k" => Key::K,
        "z" => Key::Z,
        "v" => Key::V,
        "c" => Key::C,
        "space" => Key::Space,
        "slash" | "/" => Key::Slash,
        "escape" | "esc" => Key::Escape,
        "tab" => Key::Tab,
        "enter" => Key::Enter,
        "pageup" => Key::PageUp,
        "pagedown" => Key::PageDown,
        "f6" => Key::F6,
        "shiftleft" => Key::ShiftLeft,
        "shiftright" => Key::ShiftRight,
        "ctrlleft" => Key::CtrlLeft,
        "ctrlright" => Key::CtrlRight,
        "up" | "arrowup" => Key::Arrow(Direction::Up),
        "down" | "arrowdown" => Key::Arrow(Direction::Down),
        "left" | "arrowleft" => Key::Arrow(Direction::Left),
        "right" | "arrowright" => Key::Arrow(Direction::Right),
        digit if digit.len() == 1 && digit.as_bytes()[0].is_ascii_digit() => {
            Key::Digit(digit.parse().unwrap())
        }
        other => return Err(format!("unknown key {other}")),
    };
    Ok(key)
}

fn world(
    args: &Value,
    controls: &mut Controls,
    pointer: &SystemPointer<'_>,
    root: &Path,
) -> Result<Value, String> {
    match args
        .get("action")
        .and_then(Value::as_str)
        .unwrap_or_default()
    {
        "close" => {
            let effects = controls.game.disconnect();
            controls.apply(effects, pointer);
            controls.sync_ui(pointer);
        }
        "open" => {
            let mode = args
                .get("mode")
                .and_then(Value::as_str)
                .unwrap_or("sandbox");
            let destination = match mode {
                "demo" => Destination::Demo,
                "sandbox" | "survival" => {
                    let save = confined_path(
                        root,
                        args.get("save")
                            .and_then(Value::as_str)
                            .unwrap_or_else(|| default_save_name(mode)),
                    )?;
                    if let Some(parent) = save.parent() {
                        fs::create_dir_all(parent).map_err(|e| e.to_string())?;
                    }
                    Destination::Singleplayer {
                        save,
                        name: args
                            .get("name")
                            .and_then(Value::as_str)
                            .unwrap_or("MCP Tester")
                            .to_owned(),
                        mode: if mode == "survival" {
                            GameMode::Survival
                        } else {
                            GameMode::Sandbox
                        },
                    }
                }
                other => return Err(format!("unknown world mode {other}")),
            };
            let effects = controls.game.enter_destination(destination);
            controls.apply(effects, pointer);
            controls.sync_ui(pointer);
        }
        other => return Err(format!("unknown world action {other}")),
    }
    Ok(state(controls))
}

fn default_save_name(mode: &str) -> &'static str {
    if mode == "survival" {
        "survival.bin"
    } else {
        "sandbox.bin"
    }
}

fn screenshot(
    args: &Value,
    pending: &mut Option<PendingScreenshot>,
    root: &Path,
) -> Result<Value, String> {
    if pending.is_some() {
        return Err("a screenshot is already pending".into());
    }
    let path = confined_path(
        root,
        args.get("path")
            .and_then(Value::as_str)
            .unwrap_or("mcp-shot.png"),
    )?;
    if path.exists() {
        return Err(format!(
            "screenshot path already exists: {}",
            path.display()
        ));
    }
    if let Some(parent) = path.parent() {
        fs::create_dir_all(parent).map_err(|e| e.to_string())?;
    }
    *pending = Some(PendingScreenshot {
        path: path.clone(),
        deadline: Instant::now() + Duration::from_secs(30),
    });
    Ok(json!({"queued":true,"path":path}))
}

fn confined_path(root: &Path, value: &str) -> Result<PathBuf, String> {
    let path = Path::new(value);
    if path.is_absolute() || value.is_empty() {
        return Err("path must be a non-empty relative path".into());
    }
    let candidate = root.join(path);
    let parent = candidate
        .parent()
        .ok_or_else(|| "path has no parent".to_owned())?;
    fs::create_dir_all(parent).map_err(|e| e.to_string())?;
    let canonical_parent = parent.canonicalize().map_err(|e| e.to_string())?;
    let root = root.canonicalize().map_err(|e| e.to_string())?;
    if !canonical_parent.starts_with(&root) {
        return Err("path escapes EXA_MCP_ROOT".into());
    }
    Ok(canonical_parent.join(
        candidate
            .file_name()
            .ok_or_else(|| "path has no filename".to_owned())?,
    ))
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::{controls::Controls, ui::Status};
    use exa_native_client::{input::Mode, settings::Startup, Controller};
    use std::{
        fs,
        time::{SystemTime, UNIX_EPOCH},
    };

    fn test_root(label: &str) -> PathBuf {
        let stamp = SystemTime::now()
            .duration_since(UNIX_EPOCH)
            .expect("clock before epoch")
            .as_nanos();
        let root = Path::new(env!("CARGO_MANIFEST_DIR"))
            .join("../../target")
            .join(format!("mcp-{label}-{}-{stamp}", std::process::id()));
        fs::create_dir_all(&root).expect("create test root");
        root
    }

    #[test]
    fn initialize_and_tools_list_have_mcp_shape() {
        let initialize = Call {
            id: Some(json!(1)),
            method: "initialize".into(),
            params: json!({}),
            reply: None,
        };
        let response = protocol_call(&initialize)
            .expect("initialize recognized")
            .expect("initialize response");
        assert_eq!(response["result"]["protocolVersion"], PROTOCOL_VERSION);

        let list = Call {
            id: Some(json!(2)),
            method: "tools/list".into(),
            params: json!({}),
            reply: None,
        };
        let response = protocol_call(&list)
            .expect("tools/list recognized")
            .expect("tools/list response");
        let tools = response["result"]["tools"].as_array().expect("tool list");
        for name in ["exa_state", "exa_input", "exa_world", "exa_screenshot"] {
            assert!(tools.iter().any(|tool| tool["name"] == name));
        }
    }

    #[test]
    fn parse_keys_edges_and_text_without_leaking() {
        assert_eq!(parse_key("W").expect("w"), Key::W);
        assert_eq!(
            parse_key("arrowleft").expect("left"),
            Key::Arrow(Direction::Left)
        );
        assert_eq!(parse_key("7").expect("digit"), Key::Digit(7));
        assert_eq!(parse_edge("down").expect("edge"), Edge::Press);
        assert_eq!(parse_edge("up").expect("edge"), Edge::Release);
        assert_eq!(parse_edge("repeat").expect("edge"), Edge::Repeat);
        assert!(parse_key("unknown").is_err());
        assert!(parse_edge("unknown").is_err());
        let value = json!({"type":"text", "text":"hello"});
        assert!(matches!(
            parse_event(&value).expect("text"),
            Event::Text("hello")
        ));
    }

    #[test]
    fn confined_paths_reject_absolute_and_parent_escape() {
        let root = test_root("paths");
        assert!(confined_path(&root, "/tmp/shot.png").is_err());
        assert!(confined_path(&root, "../shot.png").is_err());
        let path = confined_path(&root, "nested/shot.png").expect("confined path");
        assert_eq!(
            path,
            root.canonicalize()
                .expect("canonical root")
                .join("nested/shot.png")
        );
    }

    #[test]
    fn world_modes_have_isolated_default_saves() {
        assert_eq!(default_save_name("sandbox"), "sandbox.bin");
        assert_eq!(default_save_name("survival"), "survival.bin");
        assert_eq!(default_save_name("other"), "sandbox.bin");
    }

    #[test]
    fn state_contains_core_acceptance_fields() {
        let controls = test_controls();
        let value = state(&controls);
        for field in [
            "flow",
            "status",
            "connected",
            "position",
            "rotation",
            "hp",
            "inventory",
            "survival",
            "actors",
            "ground_items",
            "pending_inputs",
        ] {
            assert!(value.get(field).is_some(), "missing state field {field}");
        }
    }

    fn test_controls() -> Controls {
        let root = test_root("state");
        let start = Startup::resolve(["--demo"], &root, Some(&root), |_| None).expect("startup");
        let (game, settings) = Controller::open(&start, Mode::Virtual).expect("controller");
        Controls::new(
            game,
            Mode::Virtual,
            Status::new(&start, settings, Mode::Virtual),
        )
    }
}
