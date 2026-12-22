//! Consume the prescribed actions in order. Extra waits require a receipt, terrain update or control state.
use super::{authority::Sample, frame::State, ledger::Book, stream::Stream, *};

#[path = "journey.rs"]
mod journey;

struct Review<'a> {
    log: Stream<'a>,
    state: State,
    book: Book,
    f: Value,
    shots: Value,
    stops: Vec<Value>,
    view: Option<[f64; 2]>,
    last: Option<Sample>,
    new_source: bool,
    device: u64,
    ticket: Option<String>,
}

impl<'a> Review<'a> {
    fn new(events: &'a [u8]) -> Result<Self> {
        Ok(Self {
            log: Stream::new(events)?,
            state: State::default(),
            book: Book::default(),
            f: Value::Null,
            shots: json!({}),
            stops: Vec::new(),
            view: None,
            last: None,
            new_source: false,
            device: 0,
            ticket: None,
        })
    }

    fn present(
        &mut self,
        stage: &str,
        action: &str,
        after: Option<&'static str>,
        request: Option<(usize, u64)>,
        shot: Option<&str>,
    ) -> Result<()> {
        let f = self.log.present(stage, shot)?;
        self.state
            .check(&f, action, after, self.stops.len(), request.is_some())
            .with_context(|| format!("frame {} {stage}", self.log.frames))?;
        if f["flow"] == "World" {
            let a = &f["authority"];
            let s = Sample::read(a)?;
            ensure!(a["source"] == f["source"] && a["generation"] == f["generation"]);
            if let Some(old) = &self.last {
                s.follows(old, self.new_source)?;
            } else {
                ensure!(s.balance.step()? == 0);
                for i in 0..4 {
                    ensure!(s.facts["devices"][i]["revision"] == i + 1);
                }
            }
            self.new_source = false;
            self.book.sample(&f, &s, !self.stops.is_empty())?;
            if matches!(stage, "Details" | "Confirm") || stage == "Drained" && self.ticket.is_some()
            {
                self.book.settled(7)?;
                ensure!(self.ticket.is_some() && self.device == 4);
                ensure!(f["utility"]["target"] == 4 && f["layout"]["panel"] == "Inspection");
                ensure!(s.facts == self.sample()?.facts && s.balance.step()? == 7);
            }
            if matches!(stage, "Two" | "Three") {
                self.book.settled(3)?;
                ensure!(self.device == 3 && self.ticket.is_none());
                ensure!(s.facts == self.sample()?.facts && s.balance.reserve == 6);
                // The action frame shows the old quantity. The next frame must add exactly one.
                let old = if stage == "Two" { 1 } else { 2 };
                let changed = self.f["stage"] == stage && self.f["action"] == "Inspection";
                panel::quantity(&f, old + u64::from(changed))?;
            }
            if matches!(stage, "MaxPage" | "Max" | "MaxTop")
                || (stage == "Rejected" && self.device == 3)
            {
                self.book.settled(2)?;
                ensure!(self.device == 3 && f["layout"]["panel"] == "Inspection");
                ensure!(
                    s.facts == self.sample()?.facts,
                    "device or inventory changed while adjusting quantity"
                );
                panel::shortage(&f)?;
                if f["layout"]["boxes"].get("rejected").is_some() {
                    ensure!(stage == "Rejected" && self.f["stage"] == "Rejected");
                    ensure!(self.f["action"] == "Inspection" || self.has("rejected"));
                }
            }
            if f["layout"]["panel"] == "Inspection" {
                ensure!(self.device > 0 && f["utility"]["inspection"] == self.device);
                panel::center(&f["layout"], "设备检查")?;
            } else {
                ensure!(f["utility"]["inspection"].is_null());
            }
            if let Some((n, id)) = request {
                ensure!(self.device == id && self.stops.is_empty() && s.balance.step()? == n - 1);
                self.book.ready(s.tick, n - 1)?;
                self.book.dispatch(id, &f["after_status"])?;
            }
            self.last = Some(s);
        } else {
            ensure!(request.is_none());
        }
        let u = &f["utility"];
        if let Some(ticket) = &self.ticket {
            ensure!(u["confirmation"] == ticket.as_str() && u["ticket_same"] == true);
            if self.device == 4 && f["layout"]["boxes"].get("exact").is_some() {
                let balance = &self.sample()?.balance;
                ensure!(
                    u["exact"]
                        == format!(
                            "精确损耗　{} mol 原水，内能 {} J。",
                            balance.moles, balance.energy
                        ),
                    "Drain amounts do not match the route balance"
                );
            }
        } else if !u["confirmation"].is_null() {
            ensure!(
                matches!(stage, "Discard" | "Drain" | "Review" | "DrainFirst")
                    && u["ticket_same"] == false
            );
            ensure!(self.f["action"] == "Inspection" && self.f["stage"] == stage);
            self.ticket = Some(panel::confirmation(&f, self.sample()?)?);
        } else {
            ensure!(u["ticket_same"] == false && u["exact"].is_null());
        }
        self.f = f;
        Ok(())
    }

    fn show(&mut self, stage: &str) -> Result<()> {
        self.present(stage, "None", None, None, None)
    }

    fn sample(&self) -> Result<&Sample> {
        self.last.as_ref().context("missing authoritative frame")
    }

    fn has(&self, key: &str) -> bool {
        self.f["layout"]["boxes"].get(key).is_some()
    }

    fn shot(&mut self, index: usize) -> Result<()> {
        let name = SHOTS[index];
        let stage = self.f["stage"].as_str().context("stage")?.to_owned();
        panel::checkpoint(index, &self.f, self.sample()?, &self.book)?;
        let armed = self.log.frames;
        self.present(&stage, "None", None, None, Some(name))?;
        panel::checkpoint(index, &self.f, self.sample()?, &self.book)?;
        let f = &self.f;
        ensure!(self.log.frames == armed + 1 && self.shots.get(name).is_none());
        self.shots[name] = json!({"armed":armed,"present":self.log.frames,"stage":stage,
            "generation":f["generation"],"source":f["source"],"tick":f["authority"]["tick"],
            "ack":f["authority"]["ack"],"boxes":f["layout"]["boxes"],"ppp":f["ppp"],
            "drawing":f["utility"]["drawing"],"solid":f["solid"],"slot":f["authority"]["slot"],
            "rgba_sha256":f["rgba_sha256"]});
        Ok(())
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
        let next = match (key, panel) {
            ("Escape", "None") => "Pause",
            ("E", "None") | ("Escape" | "PageUp" | "PageDown", "Inspection") => "Inspection",
            _ => anyhow::bail!("unexpected key or panel"),
        };
        self.event(
            json!({"virtual":"key","key":key,"edges":["down","up"],"ui_consumed":panel!="None"}),
            next,
            "Free",
        )
    }

    fn click(&mut self, name: &'static str, stage: &str) -> Result<()> {
        let panel = self.state.panel;
        let mut p = input::Pointer::default();
        ensure!(self.state.capture == "Free");
        let capture = if name == "视角" { "Captured" } else { "Free" };
        let (action, after) = match name {
            "单人游戏" => ("None", "SinglePlayer"),
            "生存世界" => ("StartSurvival", "Busy"),
            "返回主菜单" => ("Disconnect", "Busy"),
            "退出游戏" => ("RequestExit", "None"),
            "视角" | "展开详情" => ("None", panel),
            _ => ("Inspection", "Inspection"),
        };
        let preset = matches!(name, "64 份" | "+1" | "确认排空")
            .then(|| panel::center(&self.f["layout"], name))
            .transpose()?;
        self.event(p.hover(&self.f["layout"], name)?, panel, "Free")?;
        self.show(stage)?;
        if let Some(point) = preset {
            ensure!(panel::center(&self.f["layout"], name)? == point);
        }
        if name == "视角" {
            ensure!(self.f["after_consumes"] == false);
        }
        self.event(p.down(&self.f["layout"], name)?, panel, capture)?;
        self.show(stage)?;
        if let Some(point) = preset {
            ensure!(panel::center(&self.f["layout"], name)? == point);
        }
        self.event(p.up(name)?, panel, capture)?;
        let request = panel::submission(stage, name);
        self.present(stage, action, Some(after), request, None)?;
        if matches!(name, "取消" | "确认排空" | "确认弃置") {
            ensure!(self.ticket.take().is_some());
        }
        if let Some((n, _)) = request {
            loop {
                self.show(stage)?;
                let s = self.sample()?;
                if !self.book.waiting(s.tick, n)? {
                    ensure!(
                        s.balance.step()? == n && self.has(&format!("上次本人请求 #{n}")),
                        "Missing utility receipt #{n} or incorrect ledger step"
                    );
                    break;
                }
            }
        }
        Ok(())
    }

    fn press(&mut self, name: &'static str, stage: &str) -> Result<()> {
        ensure!(panel::submission(stage, name).is_none());
        self.click(name, stage)?;
        self.show(stage)?;
        if matches!(name, "弃置燃料…" | "排空原水…") {
            ensure!(self.ticket.is_some() && self.f["utility"]["ticket_same"] == false);
        }
        Ok(())
    }
}

pub(super) fn timeline(events: &[u8], result: &Value, report: &Value) -> Result<Value> {
    let mut r = Review::new(events)?;
    let gpu = r.log.startup(report)?;
    r.show("Focus")?;
    r.event(json!({"virtual":"focus"}), "Home", "Free")?;
    r.enter()?;
    r.run_station()?;
    r.stop()?;
    r.enter()?;
    r.inspect(1, "Reopen")?;
    r.shot(10)?;
    r.inspect(3, "Reserve")?;
    r.shot(11)?;
    r.stop()?;
    r.show("Exit")?;
    r.click("退出游戏", "Done")?;
    let mut summary = r.log.finish(result, &report["desktop"], &r.stops)?;
    summary["shots"] = r.shots;
    summary["stops"] = json!(r.stops);
    summary["gpu"] = gpu;
    summary["receipts"] = r.book.receipts()?;
    Ok(summary)
}
