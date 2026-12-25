//! Reconstruct one virtual input stream, including the frame that handles each request.
use super::{gesture, state::Ledger};
use anyhow::{ensure, Context, Result};
use serde_json::{json, Value};

#[derive(Clone, Copy)]
enum Input {
    Click(&'static str),
    Key(&'static str, &'static str),
    Jump(bool),
    Draft,
    Focus,
}
use Input::*;

const STEPS: &[(usize, &str, Input)] = &[
    (0, "Focus", Focus),
    (0, "Single", Click("single")),
    (0, "Survival", Click("survival")),
    (0, "Acquire", Click("view")),
    (2, "Injury", Key("Slash", "None")),
    (2, "Aid(Type)", Draft),
    (2, "Aid(Draft)", Key("Enter", "Journal")),
    (2, "Aid(Submit)", Key("Escape", "Journal")),
    (2, "Aid(Return)", Key("Tab", "None")),
    (2, "Aid(Bag)", Key("B", "Inventory")),
    (2, "Aid(Select)", Key("Arrow(Up)", "Body")),
    (3, "Aid(Triage)", Key("Enter", "Body")),
    (3, "Aid(First)", Key("Enter", "Body")),
    (4, "Aid(Cancel)", Key("Enter", "Body")),
    (4, "Aid(Second)", Key("Tab", "Body")),
    (4, "Aid(Close)", Click("view")),
    (4, "Aid(Jump)", Jump(true)),
    (4, "Aid(Air)", Jump(false)),
    (4, "Aid(Land)", Key("Tab", "None")),
    (4, "Aid(Again)", Key("B", "Inventory")),
    (4, "Aid(Choose)", Key("Arrow(Up)", "Body")),
    (5, "Aid(Interrupted)", Key("Enter", "Body")),
    (7, "Aid(Wrapped)", Click("rest")),
    (7, "Aid(Rest)", Click("finish")),
    (8, "Aid(Rested)", Key("Tab", "Body")),
    (8, "Aid(Pause)", Key("Escape", "None")),
    (8, "Pause", Click("home")),
    (8, "Single", Click("single")),
    (8, "Survival", Click("survival")),
    (8, "Enter", Key("Tab", "None")),
    (8, "Aid(Reopen)", Key("B", "Inventory")),
    (9, "Aid(Verify)", Key("Tab", "Body")),
    (9, "Aid(CloseBody)", Key("Escape", "None")),
    (9, "Pause", Click("home")),
    (9, "Exit", Click("quit")),
];

#[derive(Default)]
pub(super) struct Plan {
    pub(super) ledger: Ledger,
    pub(super) last: u64,
    pub(super) batches: u64,
    step: usize,
    edge: usize,
    pixel: [f64; 2],
    action: Option<&'static str>,
    request: Option<u64>,
    walked: bool,
    walking: bool,
    hit: bool,
}

impl Plan {
    pub(super) fn frame(&mut self, r: &Value, reopened: bool) -> Result<()> {
        ensure!(r["action"] == self.action.take().unwrap_or("None"));
        if r["flow"] == "World" {
            let a = &r["authority"];
            self.ledger.observe(a, reopened)?;
            self.hit |= r["stage"] == "Approach"
                && a["hp"] == 96
                && r["particles"].as_u64().is_some_and(|p| p > 0);
        } else {
            ensure!(self.request.is_none());
        }
        if let Some(id) = self.request.take() {
            self.ledger.issue(id)?;
        }
        Ok(())
    }

    pub(super) fn input(&mut self, e: &Value, r: &Value, photos: usize) -> Result<()> {
        let frame = r["present"].as_u64().context("Missing presentation")?;
        self.batches += 1;
        ensure!(
            frame > self.last
                && e["after_present"] == frame
                && e["batch"] == self.batches
                && self.batches <= 2048
                && (self.edge == 0 || frame == self.last + 1)
        );
        self.last = frame;
        let kind = e["virtual"].as_str().context("Missing input kind")?;
        let fields = e.as_object().context("Missing input fields")?.len();
        let a = &r["authority"];
        let layout = &r["layout"];
        if kind == "travel" {
            ensure!(
                fields == 7
                    && self.step == 4
                    && photos == 1
                    && r["stage"] == "Approach"
                    && e["capture"] == "Captured"
                    && r["capture"] == "Captured"
                    && layout["panel"] == "None"
                    && e["attack"] == false
            );
            if let Some(go) = e["walk_jump"].as_bool() {
                ensure!(go != self.walking);
                self.walked |= go;
                self.walking = go;
            } else {
                ensure!(e.get("walk_jump") == Some(&Value::Null));
            }
            ensure!(e.get("aim").is_some());
            return gesture::aim(e);
        }
        let &(count, stage, input) = STEPS.get(self.step).context("Extra aid input")?;
        ensure!(count == photos && (self.edge > 0 || r["stage"] == stage));
        match input {
            Focus => ensure!(
                kind == "focus"
                    && fields == 4
                    && frame == 1
                    && e["capture"] == "Free"
                    && r["flow"] == "Home"
            ),
            Draft => ensure!(
                kind == "spawn"
                    && fields == 5
                    && e["text"] == "spawn"
                    && e["capture"] == "Free"
                    && layout["panel"] == "Journal"
                    && layout["editing"] == true
            ),
            Jump(pressed) => {
                ensure!(
                    kind == "jump"
                        && fields == 5
                        && e["pressed"] == pressed
                        && e["capture"] == "Captured"
                        && r["capture"] == "Captured"
                        && layout["panel"] == "None"
                        && a["grounded"] == pressed
                        && a["care"]["request"] == 3
                        && self.ledger.jumped != pressed
                );
            }
            Key(key, panel) => {
                let common = matches!(key, "Escape" | "Slash") || panel == "Journal";
                ensure!(
                    fields == 7
                        && kind == if common { "key" } else { "aid-key" }
                        && e["key"] == key
                        && e["capture"] == "Free"
                        && r["after_panel"] == panel
                        && e["edges"] == json!(["down", "up"])
                        && e["ui_consumed"] == (panel != "None")
                );
                match (key, panel) {
                    ("Slash", _) => ensure!(
                        self.hit && self.walked && !self.walking && r["png"] == "injury.png"
                    ),
                    ("Enter", "Journal") => {
                        ensure!(layout["editing"] == true && layout["boxes"]["spawn"].is_array());
                        self.action = Some("Spawn");
                    }
                    ("Arrow(Up)", "Body") => self.action = Some("Items"),
                    ("Enter", "Body") => {
                        self.action = Some("Items");
                        self.request = Some(self.ledger.issued + 1);
                    }
                    ("Tab", "None") if photos == 2 || photos == 4 => {
                        ensure!(a["grounded"] == true && a["care"]["near_spawn"] == true);
                        if photos == 4 {
                            ensure!(self.ledger.landed);
                        }
                    }
                    _ => {}
                }
            }
            Click(label) => {
                let view = label == "view";
                ensure!(
                    e["target"] == label
                        && kind == ["hover", "left-down", "left-up"][self.edge]
                        && fields == [6, 8, 5][self.edge]
                );
                ensure!(
                    e["capture"]
                        == if view && self.edge > 0 {
                            "Captured"
                        } else {
                            "Free"
                        }
                );
                if self.edge < 2 || !view {
                    let center = gesture::target(layout, label)?;
                    if self.edge == 0 {
                        self.pixel = serde_json::from_value(e["pixel"].clone())?;
                    }
                    let tolerance = if self.edge == 2 && matches!(label, "rest" | "finish") {
                        1.25
                    } else {
                        0.001
                    };
                    ensure!(
                        (center[0] - self.pixel[0]).abs() <= tolerance
                            && (center[1] - self.pixel[1]).abs() < 0.001
                    );
                    if self.edge < 2 {
                        ensure!(
                            serde_json::from_value::<[f64; 2]>(e["pixel"].clone())? == self.pixel
                        );
                    }
                }
                if self.edge == 1 {
                    ensure!(e["handled"] == !view && e["ui_consumed"] == !view);
                }
                if self.edge < 2 {
                    self.edge += 1;
                    return Ok(());
                }
                self.edge = 0;
                self.action = match label {
                    "survival" => Some("Survival"),
                    "rest" | "finish" => {
                        self.request = Some(if label == "rest" { 5 } else { 6 });
                        Some("Items")
                    }
                    "home" => Some("Disconnect"),
                    "quit" => Some("Exit"),
                    _ => None,
                };
            }
        }
        self.step += 1;
        Ok(())
    }

    pub(super) fn finish(self) -> Result<u64> {
        ensure!(
            self.step == STEPS.len()
                && self.action.is_none()
                && self.request.is_none()
                && self.edge == 0
                && self.ledger.issued == 6
                && self.ledger.landed
        );
        Ok(self.batches)
    }
}
