use super::*;

impl Trace {
    pub(super) fn input(&mut self, f: &Value, batch: &Value, event: &str) -> Result<()> {
        let mut expected = if let Some(target) = event.strip_prefix('+') {
            let view = target == "视角";
            let pixel = if view {
                json!([640, 400])
            } else {
                f["layout"]["labels"]
                    .get(target)
                    .context("missing click target")?
                    .clone()
            };
            json!({"virtual":"left-down","pixel":pixel,"target":target,
                "ui_consumed":!view,"handled":!view})
        } else if let Some(target) = event.strip_prefix('-') {
            json!({"virtual":"left-up","target":target})
        } else {
            match event {
                "focus" => json!({"virtual":"focus"}),
                "preedit" => json!({"virtual":"ime-preedit","text":"河"}),
                "commit" => {
                    json!({"virtual":"ime-commit-echo","text":"河谷","edges":["down","up"]})
                }
                "w" => json!({"virtual":"w-down","ui_consumed":true}),
                "7" => {
                    json!({"virtual":"w-up-7","ui_consumed":true,"edges":["w-up","7-down","7-up"]})
                }
                "Tab" | "Digit(9)" | "Enter" | "Escape" => json!({
                    "virtual":"key","key":event,"edges":["down","up"],"ui_consumed":f["after_consumes"]
                }),
                _ => anyhow::bail!("unknown test input"),
            }
        };
        let pause = event == "Escape" && f["after_panel"] == "None";
        let open = event == "Tab" && f["after_panel"] == "None";
        let captured = matches!(event, "+视角" | "-视角" | "Digit(9)");
        let next = frame::scope(&batch["scope"])?;
        if open || pause {
            ensure!(next > self.scope);
        } else {
            ensure!(next == self.scope);
        }
        self.scope = next;
        expected["batch"] = json!(self.batches);
        expected["after_present"] = json!(self.frames);
        expected["panel"] = if pause {
            json!("Pause")
        } else {
            f["after_panel"].clone()
        };
        expected["capture"] = json!(if captured { "Captured" } else { "Free" });
        expected["scope"] = batch["scope"].clone();
        ensure!(
            &expected == batch,
            "input differs from layout, scope or batch"
        );
        Ok(())
    }
}
