//! Follow visible actions. Idle frames cannot replace clicks or confirmations.
use super::*;

#[cfg(test)]
#[path = "activation.rs"]
mod activation;
#[cfg(test)]
#[path = "details.rs"]
mod details;
#[cfg(test)]
#[path = "paging.rs"]
mod paging;

impl Review<'_> {
    pub(super) fn enter(&mut self) -> Result<()> {
        self.show("Single")?;
        self.press("单人游戏", "Survival")?;
        self.click("生存世界", "Enter")?;
        loop {
            self.show("Enter")?;
            if self.state.flow == "World" && frame::ready(&self.f) {
                break;
            }
        }
        ensure!(self.has("free") && self.has("hp") && self.f["authority"]["status"].is_null());
        if self.stops.is_empty() {
            self.shot(0)?;
        } else {
            self.book
                .reopened(&self.sample()?.facts, &self.f["authority"])?;
        }
        self.view = None;
        self.device = 0;
        Ok(())
    }

    fn capture(&mut self, next: &str) -> Result<()> {
        if self.device != 0 {
            self.key("Escape")?;
            self.present("Capture", "Inspection", Some("None"), None, None)?;
            self.device = 0;
        }
        loop {
            let blocked = self.f["after_consumes"]
                .as_bool()
                .context("panel transition barrier")?;
            self.show("Capture")?;
            if input::available(&self.f, blocked)? {
                break;
            }
        }
        self.press("视角", next)
    }

    pub(super) fn inspect(&mut self, id: u64, stage: &str) -> Result<()> {
        self.capture("Aim")?;
        let point = match id {
            1 => [29.5, 110.5, 30.5],
            3 => [31.5, 110.5, 30.5],
            4 => [33., 111.5, 31.],
            _ => anyhow::bail!("unexpected inspection target"),
        };
        self.log.batch(|row| {
            let mut e = input::motion(&mut self.view, point, row)?;
            e["panel"] = json!("None");
            e["capture"] = json!("Captured");
            e["scope"] = json!(format!("Scope({})", self.state.scope));
            Ok(e)
        })?;
        self.show("Inspect")?;
        ensure!(self.f["utility"]["target"] == id && self.state.capture == "Captured");
        self.device = id;
        self.key("E")?;
        self.show(stage)
    }

    // Use the consumed presentation timestamp. Geometry changes do not reset the timer and stable frames can straddle the threshold.
    fn wait_stable<const N: usize>(&mut self, stage: &str, labels: [&str; N]) -> Result<()> {
        let mut first = None;
        let mut previous = None;
        let mut consecutive = 0;
        for _ in 0..256 {
            self.show(stage)?;
            let now = self.log.us;
            let elapsed = now
                .checked_sub(*first.get_or_insert(now))
                .context("page-down presentation time regressed")?;
            if stage == "MaxPage" {
                panel::claim_amount(&self.f, 1)?;
            }
            let mut bounds = [[0_f64; 4]; N];
            for (rect, label) in bounds.iter_mut().zip(labels) {
                *rect = serde_json::from_value(self.f["layout"]["boxes"][label].clone())?;
            }
            consecutive = if previous.replace(bounds) == Some(bounds) {
                consecutive + 1
            } else {
                1
            };
            if elapsed >= 900_000 && consecutive >= 3 {
                return Ok(());
            }
        }
        anyhow::bail!("{stage} bounds failed to settle within 256 frames of page-down")
    }

    // Page only if the shortage capture lacks the complete control. Ignore DPI and later inputs.
    fn reject_batch(&mut self) -> Result<()> {
        ensure!(self.f["readback"] == true && self.f["png"] == "shortage.png");
        ensure!(self.f["stage"] == "Shortage" && !self.has("rejected"));
        panel::claim_amount(&self.f, 1)?;
        let paged = !self.has("64 份");
        if paged {
            self.key("PageDown")?;
            self.wait_stable("MaxPage", ["64 份"])?;
        }
        self.press("64 份", "Max")?;
        if paged {
            self.key("PageUp")?;
            self.show("MaxTop")?;
        }
        for label in ["shortage", "饮用水　可取 0 份", "上次本人请求 #2"] {
            panel::center(&self.f["layout"], label)?;
        }
        panel::claim_amount(&self.f, 64)?;
        ensure!(!self.has("rejected"));
        self.press("整批领取 64 份饮用水", "Rejected")
    }

    // The first release focuses +1. Activate it once on the same inspection page in the next frame.
    fn select_three(&mut self) -> Result<()> {
        ensure!(self.f["readback"] == true && self.f["png"] == "produced.png");
        self.book.settled(3)?;
        panel::quantity(&self.f, 1)?;
        self.press("+1", "Two")?;
        self.event(
            json!({"virtual":"key","key":"Enter","edges":["down","up"],"ui_consumed":true}),
            "Inspection",
            "Free",
        )?;
        self.present("Three", "Inspection", Some("Inspection"), None, None)?;
        self.show("Three")
    }

    fn read_details(&mut self) -> Result<()> {
        ensure!(
            self.has("收起详情") && self.ticket.is_some(),
            "Expected expanded details with a pending ticket"
        );
        let scroll = !self.has("moles") || !self.has("energy");
        if scroll {
            self.key("PageDown")?;
            self.wait_stable("Details", ["moles", "energy"])?;
        }
        // The reservation counts toward the wait limit. Read back immediately without waiting again.
        let boxes = &self.f["layout"]["boxes"];
        let armed = [boxes["moles"].clone(), boxes["energy"].clone()];
        self.shot(9)?;
        if scroll {
            let boxes = &self.f["layout"]["boxes"];
            ensure!(boxes["moles"] == armed[0] && boxes["energy"] == armed[1]);
            self.key("PageUp")?;
            self.show("Confirm")?;
            panel::confirmation(&self.f, self.sample()?)?;
        }
        ensure!(
            self.f["utility"]["ticket_same"] == true && self.has("确认排空"),
            "Drain confirmation lost its ticket"
        );
        Ok(())
    }

    pub(super) fn run_station(&mut self) -> Result<()> {
        self.inspect(1, "Wood")?;
        ensure!(self.has("燃料余量　0 J"), "Fuel was not discarded");
        self.press("第 1 格", "Coal")?;
        ensure!(
            self.f["utility"]["selected"] == 1 && self.has("装入第 1 格 × 1"),
            "Fuel slot did not reset after reopening"
        );
        self.press("第 12 格", "Fuel")?;
        ensure!(self.f["utility"]["selected"] == 12);
        self.shot(1)?;
        self.click("装入第 12 格 × 1", "Loaded")?;
        self.shot(2)?;
        self.press("弃置燃料…", "Review")?;
        self.press("取消", "Cancelled")?;
        ensure!(self.ticket.is_none() && self.f["utility"]["confirmation"].is_null());
        self.inspect(3, "Cancelled")?;
        self.click("启动", "Shortage")?;
        while !self.f["authority"]["devices"][2]["reading"]["status"]
            .as_str()
            .is_some_and(|s| s.contains("供电不足"))
        {
            self.show("Shortage")?;
        }
        self.shot(3)?;
        self.reject_batch()?;
        self.shot(4)?;
        self.inspect(1, "Rejected")?;
        self.click("启动", "Power")?;
        self.inspect(3, "Produced")?;
        while self.sample()?.balance.reserve < 6 {
            self.show("Produced")?;
        }
        ensure!(self.f["utility"]["amount"] == 1);
        self.shot(5)?;
        self.select_three()?;
        self.click("整批领取 3 份饮用水", "Claimed")?;
        self.shot(6)?;
        self.click("停机", "PurifierOff")?;
        self.inspect(1, "PurifierOff")?;
        self.click("停机", "GeneratorOff")?;
        self.press("弃置燃料…", "Discard")?;
        self.shot(7)?;
        self.click("确认弃置", "Discarded")?;
        ensure!(
            self.has("燃料余量　0 J"),
            "Expected zero fuel after reopening"
        );
        self.inspect(4, "Discarded")?;
        self.press("排空原水…", "DrainFirst")?;
        self.press("取消", "DrainCancel")?;
        ensure!(self.ticket.is_none() && self.f["utility"]["confirmation"].is_null());
        self.press("排空原水…", "Drain")?;
        self.shot(8)?;
        self.press("展开详情", "Details")?;
        self.read_details()?;
        self.click("确认排空", "Drained")?;
        ensure!(self.ticket.is_none());
        Ok(())
    }

    pub(super) fn stop(&mut self) -> Result<()> {
        self.capture("Pause")?;
        self.key("Escape")?;
        self.show("Home")?;
        ensure!(self.has("游戏菜单"), "Pause menu missing");
        self.click("返回主菜单", "Stop")?;
        loop {
            self.show("Stop")?;
            if self.state.flow == "Home" {
                break;
            }
        }
        let facts = &self
            .last
            .as_ref()
            .context("no online record at shutdown")?
            .facts;
        self.book.stop(&self.f, facts)?;
        self.stops
            .push(json!({"present":self.log.frames,"manifest_bytes":self.f["manifest_bytes"]}));
        self.new_source = true;
        Ok(())
    }
}
