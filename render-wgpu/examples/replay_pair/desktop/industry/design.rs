use super::*;

fn revision(i: &Value) -> Result<u64> {
    frame::scope(&i["revision"])
}

fn solved(i: &Value) -> Result<()> {
    let r = &i["report"];
    ensure!(i["solved"] == true && i["design"] == document(6)["design"]);
    ensure!(r["phase"] == "Completed" && r["outdated"] == false && r["stages"] == 7);
    ensure!(number(r, "request")? > 0);
    for key in ["condenser_w", "reboiler_w"] {
        ensure!(r[key].as_f64().is_some_and(|v| v > 0.));
    }
    Ok(())
}

impl Review<'_> {
    fn design_click(&mut self, target: &'static str, stage: &str) -> Result<()> {
        self.click(target, stage, "Design", "Design")
    }

    pub(super) fn design(&mut self) -> Result<Value> {
        self.show("Design")?;
        self.key("J")?;
        self.show("Calculate")?;
        let initial = &self.f["industry"];
        ensure!(initial["design"] == document(6)["design"] && initial["column"].is_null());
        ensure!(initial["report"]["phase"] == "Ready");
        let opened = revision(initial)?;
        self.design_click("计算设计", "Report")?;
        loop {
            self.show("Report")?;
            let i = &self.f["industry"];
            ensure!(i["design"] == document(6)["design"] && revision(i)? > opened);
            if i["report"]["phase"] == "Completed" {
                solved(i)?;
                break;
            }
            ensure!(matches!(
                i["report"]["phase"].as_str(),
                Some("Queued" | "Running")
            ));
        }
        let report = self.f["industry"]["report"].clone();
        self.show("report")?;
        ensure!(self.f["industry"]["report"] == report && self.has("matched"));
        solved(&self.f["industry"])?;
        let calculated = revision(&self.f["industry"])?;
        self.show("Save")?;
        self.design_click("保存设计", "Saved")?;
        ensure!(!self.book.saved);
        loop {
            self.show("Saved")?;
            let i = &self.f["industry"];
            ensure!(i["report"] == report && revision(i)? == calculated);
            solved(i)?;
            if self.has("saved") {
                break;
            }
        }
        let saved = self.f["industry"]["file"].clone();
        ensure!(saved == self.f["industry"]["design"]);
        self.design_click("板数+", "Changed")?;
        self.show("Changed")?;
        let changed = self.f["industry"]["design"].clone();
        let edited = revision(&self.f["industry"])?;
        ensure!(edited > calculated && changed == document(7)["design"]);
        let mut stale = report.clone();
        stale["outdated"] = json!(true);
        ensure!(self.f["industry"]["report"] == stale && self.f["industry"]["solved"] == false);
        self.design_click("导入设计", "Imported")?;
        loop {
            self.show("Imported")?;
            let i = &self.f["industry"];
            ensure!(i["column"].is_null());
            if self.has("imported") {
                ensure!(i["report"] == report && i["solved"] == true);
                break;
            }
            ensure!(i["report"] == stale && i["solved"] == false);
            ensure!(i["design"] == changed && revision(i)? == edited);
        }
        let imported = self.f["industry"]["design"].clone();
        let restored = revision(&self.f["industry"])?;
        ensure!(restored > edited && imported == saved);
        self.design_click("用于建造", "Frozen")?;
        self.show("Frozen")?;
        let i = &self.f["industry"];
        let frozen = revision(i)?;
        ensure!(frozen > restored && self.has("frozen") && i["design"] == imported);
        ensure!(designs(&saved, &changed, &imported, &i["column"])? == 6);
        self.leave("CaptureTower", "Design", "Select(2)")?;
        self.select(2)?;
        self.key("B")?;
        for stage in ["Applied", "applied"] {
            self.show(stage)?;
            ensure!(
                self.has("tower") && self.has("导入塔体设计"),
                "Tower design import control missing"
            );
            ensure!(self.f["industry"]["column"] == saved);
        }
        self.leave("CapturePause", "Build", "Background")?;
        Ok(
            json!({"report":report,"saved":saved,"changed":changed,"imported":imported,
            "applied":saved,"revisions":[calculated,edited,restored,frozen]}),
        )
    }

    pub(super) fn background(&mut self) -> Result<()> {
        self.show("Background")?;
        ensure!(
            self.f["industry"]["drawing"]["meter"] == self.shots["meter.png"]["drawing"]["meter"]
        );
        self.aim(build::beside(&self.f)?)?;
        self.show("Pause")?;
        self.background_meter()?;
        self.key("Escape")?;
        for stage in ["Pause", "pause"] {
            self.show(stage)?;
            ensure!(
                self.has("游戏菜单"),
                "Pause title missing behind instrument review"
            );
            self.background_meter()?;
        }
        self.click("设置", "Settings", "None", "Settings")?;
        for stage in ["Settings", "settings"] {
            self.show(stage)?;
            ensure!(
                self.has("设置"),
                "Settings title missing behind instrument review"
            );
            self.background_meter()?;
        }
        self.key("Escape")?;
        self.frame("Home", "None", Some("Pause"))
    }

    fn background_meter(&self) -> Result<()> {
        pixels::background(
            &self.f["industry"]["drawing"],
            &self.shots["meter.png"]["drawing"],
            number(&self.book.last["tank"], "id")?,
            number(&self.book.last["pump"], "id")?,
        )?;
        ledger::readings(&self.book.last)
    }
}
