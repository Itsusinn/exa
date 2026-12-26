//! Information from successfully presented frames only.
use crate::controls::Controls;
use exa_client_runtime::Flow;
use serde_json::{json, Value};
use std::time::{Duration, Instant};

pub(super) fn state(controls: &Controls) -> Value {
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
        "player_id": model.player_id,
        "player_ids": model.actors.iter().filter(|actor| actor.kind == 0).map(|actor| actor.id).collect::<Vec<_>>(),
        "ground_items": model.items.len(),
        "pending_inputs": model.pending.len(),
        "terrain_revision": model.revision,
        "focused": controls.focused,
        "capture": format!("{:?}", controls.game.capture()),
    })
}

#[derive(Default)]
pub(crate) struct Render {
    pub number: u64,
    pub generation: u64,
    pub flow: Flow,
    pub destination_ready: bool,
    pub stats: Value,
}

impl Render {
    pub fn current(&self, controls: &Controls) -> bool {
        let frame = controls.game.frame();
        self.number > 0 && self.generation == frame.generation && self.flow == frame.flow
    }

    pub fn read(&self, controls: &Controls) -> Result<Value, String> {
        if !self.current(controls) {
            return Err("no frame presented yet for this world".into());
        }
        Ok(self.stats.clone())
    }
}

pub(super) struct Wait {
    flow: Option<Flow>,
    ready: Option<bool>,
    connected: Option<bool>,
    destination_ready: Option<bool>,
    frame: u64,
    deadline: Instant,
}

impl Wait {
    pub fn new(args: &Value, frame: u64) -> Result<Self, String> {
        let args = args.as_object().ok_or("expected wait arguments")?;
        if args.keys().any(|k| {
            !matches!(
                k.as_str(),
                "flow" | "ready" | "connected" | "destination_ready" | "frames" | "timeout_ms"
            )
        }) {
            return Err("unsupported wait condition".into());
        }
        let flag = |key: &str| {
            args.get(key)
                .map(|v| {
                    v.as_bool()
                        .ok_or_else(|| format!("{key} must be a boolean"))
                })
                .transpose()
        };
        let positive = |key: &str, default: u64| {
            args.get(key).map_or(Ok(default), |v| {
                v.as_u64()
                    .filter(|n| *n > 0)
                    .ok_or_else(|| format!("{key} must be a positive integer"))
            })
        };
        let flow = args
            .get("flow")
            .map(|v| match v.as_str() {
                Some("Home") => Ok(Flow::Home),
                Some("Entering") => Ok(Flow::Entering),
                Some("World") => Ok(Flow::World),
                Some("Stopping") => Ok(Flow::Stopping),
                _ => Err("unsupported wait flow"),
            })
            .transpose()?;
        let timeout = positive("timeout_ms", 30_000)?;
        if timeout > 180_000 {
            return Err("timeout exceeds 180000 ms".into());
        }
        let frames = positive("frames", u64::from(args.keys().all(|k| k == "timeout_ms")))?;
        Ok(Self {
            flow,
            ready: flag("ready")?,
            connected: flag("connected")?,
            destination_ready: flag("destination_ready")?,
            frame: frame.checked_add(frames).ok_or("frame counter overflow")?,
            deadline: Instant::now() + Duration::from_millis(timeout),
        })
    }

    pub fn poll(&self, controls: &Controls, render: &Render) -> Option<Result<Value, String>> {
        let f = controls.game.frame();
        if Instant::now() >= self.deadline {
            return Some(Err(format!(
                "wait timed out in {:?} at frame {}",
                f.flow, render.number
            )));
        }
        if self.flow.is_some_and(|v| v != f.flow)
            || self.ready.is_some_and(|v| v != f.world.ready)
            || self.connected.is_some_and(|v| v != f.connected)
            || self
                .destination_ready
                .is_some_and(|v| !render.current(controls) || render.destination_ready != v)
            || render.number < self.frame
        {
            return None;
        }
        let mut value = state(controls);
        value["frame"] = json!(render.number);
        value["destination_ready"] = json!(render.current(controls) && render.destination_ready);
        Some(Ok(value))
    }
}
