//! Local-only automation. The stdio worker owns JSON-RPC and only the desktop
//! event loop mutates the controller or observes a completed frame.
mod input;
mod observe;
mod session;
mod transport;
mod ui;

use crate::{
    controls::{Controls, SystemPointer},
    gpu::Shot,
};
pub(crate) use observe::Render;
use observe::{state, Wait};
use serde_json::{json, Value};
pub(crate) use session::check_menu;
use session::confined_path;
use std::{
    env, fs,
    path::{Path, PathBuf},
    sync::mpsc::{Receiver, Sender},
    time::{Duration, Instant},
};
#[cfg(feature = "window-check")]
pub(crate) use transport::authorize;
use transport::{Outcome, Request};

pub struct Bridge {
    rx: Receiver<Request>,
    root: PathBuf,
    waiting: Option<(Wait, Sender<Outcome>)>,
    shot: Option<Capture>,
}

struct Capture {
    request: Shot,
    reply: Option<Sender<Outcome>>,
}

impl Bridge {
    pub fn from_process() -> anyhow::Result<Option<Self>> {
        if cfg!(feature = "window-check") || env::var("EXA_MCP").as_deref() != Ok("1") {
            return Ok(None);
        }
        let root = session::root()?;
        Ok(Some(Self {
            rx: transport::start()?,
            root,
            waiting: None,
            shot: None,
        }))
    }

    pub fn root(&self) -> &Path {
        &self.root
    }

    pub fn shot(&self) -> Option<Shot> {
        self.shot.as_ref().map(|s| Shot {
            path: s.request.path.clone(),
            deadline: s.request.deadline,
        })
    }

    pub fn saved(&mut self, frame: u64) {
        if let Some(capture) = self.shot.take() {
            if let Some(reply) = capture.reply {
                let _ = reply.send(Ok(
                    json!({"saved":true,"path":capture.request.path,"frame":frame}),
                ));
            }
        }
    }

    // The reader serializes tools. Deferred replies never spin or hold the event loop.
    pub fn service(
        &mut self,
        controls: &mut Controls,
        pointer: &SystemPointer<'_>,
        render: &Render,
    ) -> bool {
        if self
            .shot
            .as_ref()
            .is_some_and(|s| Instant::now() >= s.request.deadline)
        {
            if let Some(reply) = self.shot.take().and_then(|s| s.reply) {
                let _ = reply.send(Err("screenshot timed out".into()));
            }
        }
        if let Some((wait, reply)) = &self.waiting {
            if let Some(result) = wait.poll(controls, render) {
                let _ = reply.send(result);
                self.waiting = None;
            }
            return false;
        }
        let Ok(request) = self.rx.try_recv() else {
            return false;
        };
        let Request::Tool(call) = request else {
            return true;
        };
        let args = &call.args;
        let outcome = match call.name.as_str() {
            "exa_state" => Ok(state(controls)),
            "exa_input" => input::send(args, controls, pointer),
            "exa_ui" => ui::call(args, controls, pointer),
            "exa_window" => input::window(args, controls, pointer),
            "exa_world" => session::world(args, controls, pointer, &self.root),
            "exa_connect" => session::connect(args, controls, pointer, &self.root),
            "exa_render_stats" => render.read(controls),
            "exa_exit" => Ok(json!({"exiting":true})),
            "exa_wait" => match Wait::new(args, render.number) {
                Ok(wait) => {
                    self.waiting = Some((wait, call.reply));
                    return false;
                }
                Err(error) => Err(error),
            },
            "exa_screenshot" => match self.screenshot(args) {
                Ok(mut shot) => {
                    if args["wait"] == true {
                        shot.reply = Some(call.reply);
                        self.shot = Some(shot);
                        return false;
                    }
                    let response = json!({"queued":true,"path":shot.request.path});
                    self.shot = Some(shot);
                    Ok(response)
                }
                Err(error) => Err(error),
            },
            unknown => Err(format!("unknown tool {unknown}")),
        };
        let _ = call.reply.send(outcome);
        false
    }

    fn screenshot(&self, args: &Value) -> Result<Capture, String> {
        if self.shot.is_some() {
            return Err("a screenshot is already pending".into());
        }
        if args.get("wait").is_some_and(|wait| !wait.is_boolean()) {
            return Err("wait must be a boolean".into());
        }
        let name = args
            .get("path")
            .map_or(Ok("mcp-shot.png"), |v| v.as_str().ok_or("invalid path"))?;
        let path = confined_path(&self.root, name)?;
        if path.exists() {
            return Err(format!(
                "screenshot path already exists: {}",
                path.display()
            ));
        }
        if let Some(parent) = path.parent() {
            fs::create_dir_all(parent).map_err(|e| e.to_string())?;
        }
        Ok(Capture {
            request: Shot {
                path,
                deadline: Instant::now() + Duration::from_secs(30),
            },
            reply: None,
        })
    }
}

fn tools() -> Value {
    json!([
        {
            "name":"exa_state",
            "description":"Read the current local client state, player position, survival values and inventory.",
            "inputSchema":{"type":"object","additionalProperties":false}
        },
        input::tool(),
        {
            "name":"exa_world",
            "description":"Open or close a demo, sandbox or survival world under EXA_MCP_ROOT.",
            "inputSchema":{"type":"object","properties":{"action":{"type":"string","enum":["open","close"]},"mode":{"type":"string","enum":["sandbox","survival","demo"]},"save":{"type":"string"},"name":{"type":"string"}},"required":["action"],"additionalProperties":false}
        },
        {
            "name":"exa_screenshot",
            "description":"Save a new PNG under EXA_MCP_ROOT. Set wait to true to receive the saved frame number after readback, otherwise the reply confirms queuing only.",
            "inputSchema":{"type":"object","properties":{"path":{"type":"string"},"wait":{"type":"boolean"}},"additionalProperties":false}
        },
        ui::tool(),
        {
            "name":"exa_connect",
            "description":"Connect to a numeric loopback address and port using a relative DER certificate path under EXA_MCP_ROOT. Use exa_wait to confirm login.",
            "inputSchema":{"type":"object","properties":{"address":{"type":"string"},"certificate":{"type":"string"},"name":{"type":"string"}},"required":["address","certificate"],"additionalProperties":false}
        },
        {
            "name":"exa_render_stats",
            "description":"Inspect the last presented terrain, draw and upload counters for the current session.",
            "inputSchema":{"type":"object","additionalProperties":false}
        },
        {
            "name":"exa_wait",
            "description":"Wait for all selected conditions and additional presented frames. The default is one new frame.",
            "inputSchema":{"type":"object","properties":{
                "flow":{"type":"string","enum":["Home","Entering","World","Stopping"]},
                "ready":{"type":"boolean"},"connected":{"type":"boolean"},"destination_ready":{"type":"boolean"},
                "frames":{"type":"integer","minimum":1},"timeout_ms":{"type":"integer","minimum":1,"maximum":180000}
            },"additionalProperties":false}
        },
        {
            "name":"exa_window",
            "description":"Set virtual focus or request a physical window size in pixels.",
            "inputSchema":{"type":"object","properties":{"action":{"type":"string","enum":["focus","resize"]},"focused":{"type":"boolean"},"width":{"type":"integer","minimum":320,"maximum":4096},"height":{"type":"integer","minimum":240,"maximum":4096}},"required":["action"],"additionalProperties":false}
        },
        {
            "name":"exa_exit",
            "description":"Request normal client shutdown, including pending local saves.",
            "inputSchema":{"type":"object","additionalProperties":false}
        }
    ])
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::{controls::Controls, ui::Status};
    use exa_client_runtime::{input::Mode, settings::Startup, Controller};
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
    fn confined_paths_reject_absolute_and_parent_escape() {
        let root = test_root("paths").canonicalize().unwrap();
        assert!(confined_path(&root, "/tmp/shot.png").is_err());
        assert!(confined_path(&root, "../shot.png").is_err());
        assert!(confined_path(&root, "new/../../shot.png").is_err());
        assert!(!root.join("new").exists());
        let path = confined_path(&root, "nested/shot.png").expect("confined path");
        assert_eq!(
            path,
            root.canonicalize()
                .expect("canonical root")
                .join("nested/shot.png")
        );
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
