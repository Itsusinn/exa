//! Consume player actions in order. Each click spans hover, press, release and settlement.
use super::{frame::State, ledger::Book, stream::Stream, *};

#[path = "build.rs"]
pub(super) mod build;
#[path = "design.rs"]
mod design;

struct Review<'a> {
    log: Stream<'a>,
    state: State,
    book: Book,
    f: Value,
    shots: Value,
    stops: Vec<Value>,
    view: Option<[f64; 2]>,
}

impl Review<'_> {
    fn frame(&mut self, stage: &str, action: &str, after: Option<&'static str>) -> Result<()> {
        self.present(stage, action, after, None)
    }

    fn present(
        &mut self,
        stage: &str,
        action: &str,
        after: Option<&'static str>,
        import_edit: Option<[bool; 2]>,
    ) -> Result<()> {
        let armed = SHOTS.iter().any(|s| s.strip_suffix(".png") == Some(stage));
        let f = self.log.present(stage, armed)?;
        self.state
            .check(&f, action, after, self.stops.len(), import_edit)
            .with_context(|| format!("{stage}, presentation {}", self.log.frames))?;
        self.book.observe(&f, self.stops.len() as u64 + 1)?;
        if armed {
            let name = format!("{stage}.png");
            ensure!(self.shots.get(&name).is_none());
            self.shots[name] = json!({"present":self.log.frames,"source":f["source"],
                "generation":f["generation"],"tick":f["authority"]["tick"],
                "ack":f["authority"]["ack"],"boxes":f["layout"]["boxes"],
                "drawing":f["industry"]["drawing"],"slot":f["authority"]["slot"],
                "ppp":f["ppp"],"solid":f["solid"]});
        }
        self.f = f;
        Ok(())
    }

    fn show(&mut self, stage: &str) -> Result<()> {
        self.frame(stage, "None", None)
    }

    fn has(&self, name: &str) -> bool {
        self.f["layout"]["boxes"].get(name).is_some()
    }

    fn event(&mut self, mut e: Value, panel: &'static str, capture: &'static str) -> Result<()> {
        let state = &mut self.state;
        let changed = state.panel != panel;
        self.log.batch(|row| {
            let scope = frame::scope(&row["scope"])?;
            ensure!(if changed {
                scope > state.scope
            } else {
                scope == state.scope
            });
            state.scope = scope;
            state.panel = panel;
            state.capture = capture;
            e["panel"] = json!(panel);
            e["capture"] = json!(capture);
            e["scope"] = row["scope"].clone();
            Ok(e)
        })
    }

    fn key(&mut self, key: &str) -> Result<()> {
        let panel = self.state.panel;
        let next = match key {
            "Slash" => "Journal",
            "B" => "Build",
            "J" => "Design",
            "E" => "Inspection",
            "Escape" if panel == "None" => "Pause",
            _ => panel,
        };
        let capture = if next == "None" { "Captured" } else { "Free" };
        self.event(
            json!({"virtual":"key","key":key,"edges":["down","up"],"ui_consumed":panel!="None"}),
            next,
            capture,
        )
    }

    fn click(
        &mut self,
        name: &'static str,
        stage: &str,
        action: &str,
        after: &'static str,
    ) -> Result<()> {
        ensure!(self.state.capture == "Free");
        let panel = self.state.panel;
        let mut p = input::Pointer::default();
        let before = self.f["industry"].clone();
        // The tray stepper focuses its number field until import settles. Check only the prescribed sequence.
        let import = name == "导入设计";
        if import {
            ensure!(stage == "Imported" && panel == "Design" && action == "Design");
            ensure!(
                before["design"] == document(7)["design"] && before["report"]["outdated"] == true
            );
        }
        let unchanged = |frame: &Value| -> Result<()> {
            if import {
                ensure!(frame["industry"]["report"] == before["report"]);
                ensure!(frame["layout"]["boxes"].get("imported").is_none());
                ensure!(frame["scope"] == frame["after_scope"]);
            }
            if panel == "Design" {
                for key in ["design", "revision", "column", "file"] {
                    ensure!(
                        frame["industry"][key] == before[key],
                        "parameters changed before click settled"
                    );
                }
            }
            Ok(())
        };
        self.event(p.hover(&self.f["layout"], name)?, panel, "Free")?;
        self.present(stage, "None", None, import.then_some([false, true]))?;
        unchanged(&self.f)?;
        if name == "视角" {
            ensure!(self.f["after_consumes"] == false);
        }
        let capture = if name == "视角" { "Captured" } else { "Free" };
        self.event(p.down(&self.f["layout"], name)?, panel, capture)?;
        self.present(stage, "None", None, import.then_some([true, true]))?;
        unchanged(&self.f)?;
        self.event(p.up(name)?, panel, capture)?;
        self.present(stage, action, Some(after), import.then_some([true, false]))?;
        unchanged(&self.f)
    }

    fn capture(&mut self, stage: &str, next: &str) -> Result<()> {
        loop {
            let blocked = self.f["after_consumes"]
                .as_bool()
                .context("previous frame input owner")?;
            self.show(stage)?;
            if input::available(&self.f, blocked)? {
                break;
            }
        }
        self.click("视角", next, "None", "None")
    }

    fn enter(&mut self, shot: &str) -> Result<()> {
        self.show("Single")?;
        self.click("单人游戏", "Sandbox", "None", "SinglePlayer")?;
        self.show("Sandbox")?;
        self.click("沙盒世界", "Enter", "StartSandbox", "Busy")?;
        loop {
            self.show("Enter")?;
            if self.state.flow == "World" && frame::ready(&self.f) {
                break;
            }
        }
        self.show(shot)?;
        ensure!(self.has("hp") && self.has("free") && self.state.capture == "Free");
        ensure!(self.book.last["kit"].is_null());
        Ok(())
    }

    fn stop(&mut self) -> Result<()> {
        self.show("Home")?;
        ensure!(self.has("游戏菜单"), "Pause menu missing on exit");
        self.click("返回主菜单", "Stop", "Disconnect", "Busy")?;
        self.book.stopped = self.book.last.take();
        loop {
            self.show("Stop")?;
            if self.state.flow == "Home" {
                break;
            }
        }
        let bytes = number(&self.f, "manifest_bytes")?;
        ensure!((13..1 << 20).contains(&bytes));
        ensure!(self.f["lock_released"] == true && self.f["identity_same"] == true);
        self.stops
            .push(json!({"present":self.log.frames,"manifest_bytes":bytes}));
        Ok(())
    }

    fn kit(&mut self) -> Result<()> {
        self.capture("CaptureChat", "Slash")?;
        self.show("Slash")?;
        self.key("Slash")?;
        self.show("Text")?;
        self.event(
            json!({"virtual":"text","text":"industry kit","edges":["down","up"]}),
            "Journal",
            "Free",
        )?;
        self.show("Submit")?;
        ensure!(self.has("/industry kit"));
        let prior = number(&self.book.last, "inventory")?;
        self.key("Enter")?;
        self.frame("Kit", "Hud", None)?;
        let sent = number(&self.book.last, "tick")?;
        ensure!(self.book.last["kit"].is_null());
        loop {
            self.show("Kit")?;
            let a = &self.book.last;
            if !a["kit"].is_null() {
                ensure!(
                    number(a, "kit")? >= sent
                        && number(a, "inventory")?.checked_sub(prior) == Some(1)
                );
                ensure!(a["column_count"] == 1 && a["tank_count"] == 2 && a["pump_count"] == 2);
                break;
            }
        }
        self.key("Escape")?;
        self.frame("CaptureTank", "None", Some("None"))?;
        self.capture("CaptureTank", "Select(0)")
    }

    fn leave(&mut self, stage: &str, panel: &str, next: &str) -> Result<()> {
        self.key("Escape")?;
        self.frame(stage, panel, Some("None"))?;
        self.capture(stage, next)
    }
}

pub(super) fn timeline(events: &[u8], result: &Value, report: &Value) -> Result<Value> {
    let mut r = Review {
        log: Stream::new(events)?,
        state: State::default(),
        book: Book::default(),
        f: Value::Null,
        shots: json!({}),
        stops: vec![],
        view: None,
    };
    let gpu = r.log.startup(report)?;
    r.show("Focus")?;
    r.event(json!({"virtual":"focus"}), "Home", "Free")?;
    r.enter("hud")?;
    r.kit()?;
    r.build()?;
    let design = r.design()?;
    r.background()?;
    r.stop()?;
    r.enter("reopen")?;
    r.key("Escape")?;
    r.stop()?;
    r.show("Exit")?;
    r.click("退出游戏", "Done", "RequestExit", "None")?;
    let mut summary = r.log.finish(result, &report["desktop"], &r.stops)?;
    summary["shots"] = r.shots;
    summary["gpu"] = gpu;
    summary["stops"] = json!(r.stops);
    summary["design"] = design;
    Ok(summary)
}
