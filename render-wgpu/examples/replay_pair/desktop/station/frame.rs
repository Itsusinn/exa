//! Carry panel, capture and scope across presents, including asynchronous entry and exit.
use super::*;

pub(super) fn scope(v: &Value) -> Result<u64> {
    let n = v
        .as_str()
        .and_then(|s| s.strip_prefix("Scope("))
        .and_then(|s| s.strip_suffix(')'))
        .context("missing input scope")?
        .parse::<u64>()?;
    ensure!(n > 0 && v == &format!("Scope({n})"));
    Ok(n)
}

pub(super) fn ready(f: &Value) -> bool {
    terrain(f) && f["pending"] == 0
}

fn terrain(f: &Value) -> bool {
    f["near"] == 392
        && f["columns"] == 49
        && f["surface_ready"] == true
        && f["solid"].as_u64().is_some_and(|v| v > 0)
        && f["authority"]["ack"].as_u64().is_some_and(|v| v > 0)
}

pub(super) struct State {
    pub panel: &'static str,
    pub capture: &'static str,
    pub scope: u64,
    pub flow: &'static str,

    generation: u64,
}

impl Default for State {
    fn default() -> Self {
        Self {
            panel: "Home",
            capture: "Free",
            scope: 0,
            flow: "Home",

            generation: 0,
        }
    }
}

impl State {
    pub fn check<const OPERATION: bool>(
        &mut self,
        f: &Value,
        action: &str,
        after: Option<&'static str>,
        stops: usize,
    ) -> Result<()> {
        let round = stops as u64 + 1;
        let base = (round - 1) * 3;
        let old_flow = self.flow;
        match self.flow {
            "Entering" if f["flow"] == "World" => {
                self.flow = "World";
                self.panel = "None";
            }
            "Stopping" if f["flow"] == "Home" => {
                self.flow = "Home";
                self.panel = "Home";
            }
            _ => {}
        }
        let flow = self.flow;
        let stopped = old_flow == "Stopping" && flow == "Home";
        ensure!(f["dpi"].as_f64() == Some(1.25) && f["ppp"].as_f64() == Some(1.25));
        ensure!(f.get("manifest_bytes").is_some() == stopped);
        ensure!(f
            .get(if OPERATION {
                "after_status"
            } else {
                "after_pending"
            })
            .is_some());
        let panel = self.panel;
        let next = match action {
            "StartSurvival" => "Entering",
            "Disconnect" => "Stopping",
            "RequestExit" => "Exited",
            _ => flow,
        };
        let after = after.unwrap_or(panel);
        let world = flow == "World";
        let menu = world && panel == "Pause";
        let page = if world && !menu { "None" } else { panel };
        let layout = &f["layout"];
        ensure!(layout["panel"] == panel);
        ensure!(layout["hud"].is_array() && layout.get("hit").is_some());
        ensure!(f["after_consumes"].is_boolean());
        for key in ["focus", "source", "after_source", "authority"] {
            ensure!(f.get(key).is_some());
        }
        if !OPERATION {
            ensure!(f.get("after_focus").is_some());
        }
        if page == "None" {
            ensure!(f["focus"].is_null() && f["after_focus"].is_null());
        }
        for key in ["focus", "after_focus"] {
            ensure!(
                f[key].is_null()
                    || f[key]
                        .as_str()
                        .is_some_and(|s| !s.is_empty() && s.len() <= 96)
            );
        }
        records::fields(
            f,
            &json!({"flow":flow,"after_panel":after,"after_flow":next,
                "capture":self.capture,"after_capture":self.capture,"focused":f["stage"]!="Focus",
                "action":action,"local_error":false,"shutdown_pending":flow=="Stopping",
                "after_editing":false}),
        )?;
        if OPERATION {
            ensure!(f["ready"].is_boolean() && (world || f["ready"] == false));
        } else {
            records::fields(
                f,
                &json!({"page":page,"ready":world,"after_shutdown_pending":next=="Stopping",
            "after_local_running":f["local_running"]==true || matches!(action,"StartSurvival"|"Disconnect")}),
            )?;
        }
        if next != "Exited" && after != "None" {
            ensure!(f["after_consumes"] == true);
        }
        let before = scope(&f["scope"])?;
        ensure!(before >= self.scope);
        if self.scope > 0 && !matches!(old_flow, "Entering" | "Stopping") {
            ensure!(before == self.scope);
        }
        self.scope = scope(&f["after_scope"])?;
        ensure!(self.scope >= before && (!world || panel == after || self.scope > before));
        let running = f["local_running"]
            .as_bool()
            .context("missing local server state")?;
        let connected = f["connected"]
            .as_bool()
            .context("missing connection state")?;
        let generation = match flow {
            "Entering" => {
                ensure!(running && (f["source"].is_null() || connected && f["source"] == round));
                base + 1 + u64::from(!f["source"].is_null())
            }
            "World" => {
                ensure!(connected && running && f["source"] == round);
                base + 2
            }
            _ => {
                ensure!(!connected && f["source"].is_null() && (!running || flow == "Stopping"));
                base + if old_flow == "Stopping" { 3 } else { 0 }
            }
        };
        ensure!(generation >= self.generation && f["generation"] == generation);
        let change = matches!(action, "StartSurvival" | "Disconnect");
        self.generation = generation + u64::from(change);
        ensure!(f["after_generation"] == self.generation);
        ensure!(
            f["after_source"]
                == if change {
                    Value::Null
                } else {
                    f["source"].clone()
                }
        );
        if !world {
            ensure!(f["authority"].is_null() && f["solid"] == 0);
            if flow == "Home" {
                ensure!(f["near"] == 0 && f["columns"] == 0 && f["pending"] == 0);
                let d = &f["drawing"];
                ensure!(d["devices"] == 0 && d["glyphs"] == 0 && d.get("rows").is_none());
            }
        } else if f["stage"] != "Enter" {
            ensure!(f["authority"].is_object());
        }
        self.flow = next;
        self.panel = after;
        Ok(())
    }
}
