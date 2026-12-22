use super::*;

pub(super) fn scope(v: &Value) -> Result<u64> {
    let n = v
        .as_str()
        .and_then(|s| s.strip_prefix("Scope("))
        .and_then(|s| s.strip_suffix(')'))
        .context("input scope")?
        .parse::<u64>()?;
    ensure!(n > 0 && v == &format!("Scope({n})"));
    Ok(n)
}

fn layout(f: &Value, stage: &str, panel: &str, captured: bool) -> Result<()> {
    let l = &f["layout"];
    ensure!(l.as_object().is_some_and(|m| m.len() == 5) && l["panel"] == panel);
    ensure!(l["editing"] == (panel == "Journal"));
    let consumed = panel != "None" || matches!(stage, "Inventory" | "Resume");
    ensure!(l["consumes"] == consumed);
    let labels = l["labels"].as_object().context("missing layout")?;
    for (label, point) in labels {
        ensure!(
            matches!(
                label.as_str(),
                "hp" | "needs"
                    | "free"
                    | "随身物品"
                    | "身体状况"
                    | "随身制作"
                    | "行动记录"
                    | "发送"
                    | "沙盒世界"
                    | "多人游戏"
                    | "设置"
                    | "游戏菜单"
                    | "河"
                    | "河谷"
                    | "河谷w"
                    | "河谷w7"
                    | "单人游戏"
                    | "生存世界"
                    | "身体  B"
                    | "返回背包  B"
                    | "随身制作  C"
                    | "返回背包"
                    | "行动记录与聊天"
                    | "返回主菜单"
                    | "退出游戏"
            ),
            "Unexpected world layout label"
        );
        let [x, y] = serde_json::from_value::<[f64; 2]>(point.clone())?;
        ensure!(x > 0. && x < 1280. && y > 0. && y < 800.);
    }
    let required: &[&str] = match panel {
        "Home" => &["单人游戏", "多人游戏", "设置", "退出游戏"],
        "SinglePlayer" => &["沙盒世界", "生存世界"],
        "Pause" => &["游戏菜单", "返回主菜单"],
        "None" if captured => &["hp", "needs"],
        "None" => &["hp", "needs", "free"],
        "Inventory" => &["hp", "随身物品", "身体  B", "随身制作  C", "行动记录与聊天"],
        "Body" => &["hp", "身体状况", "返回背包  B", "needs"],
        "Craft" => &["hp", "随身制作", "返回背包"],
        "Journal" => &["hp", "行动记录", "发送"],
        "Busy" => &[],
        _ => anyhow::bail!("page and flow disagree"),
    };
    for tag in required {
        ensure!(labels.contains_key(*tag), "missing visible text {tag}");
    }
    let draft = match stage {
        "Composing" => "河",
        "Committed" => "河谷",
        "Holding" => "河谷w",
        "Draft" | "Sending" => "河谷w7",
        _ => "",
    };
    for tag in ["河", "河谷", "河谷w", "河谷w7"] {
        ensure!(
            labels.contains_key(tag) == (tag == draft),
            "preedit or draft mismatch"
        );
    }
    ensure!(labels.contains_key("free") == (panel == "None" && !captured));
    if panel != "Journal" {
        ensure!(
            l["visible_echoes"] == 0 && !labels.contains_key("发送"),
            "Journal controls or chat echoes leaked into another view"
        );
    }
    Ok(())
}

impl Trace {
    pub(super) fn frame(&mut self, f: &Value, step: Step, round: u64) -> Result<()> {
        let (stage, mut panel, mut after, _) = step;
        let stopped = stage == "Stopping" && f["flow"] == "Home";
        ensure!(f
            .as_object()
            .is_some_and(|m| m.len() == if stopped { 41 } else { 38 }));
        for key in ["focus", "after_focus", "source", "authority"] {
            ensure!(f.get(key).is_some());
        }
        for key in ["near", "pending", "columns", "solid"] {
            number(f, key)?;
        }
        let flow = match stage {
            "Entering" if f["flow"] == "Entering" => "Entering",
            "Stopping" if f["flow"] == "Stopping" => "Stopping",
            _ if matches!(panel, "Home" | "SinglePlayer") => "Home",
            _ => "World",
        };
        let waiting = matches!(flow, "Entering" | "Stopping");
        if waiting {
            panel = "Busy";
            after = "Busy";
        }
        let (action, next) = match stage {
            "Released(Survival)" => ("StartSurvival", "Entering"),
            "Released(Home)" => ("Disconnect", "Stopping"),
            "Released(Exit)" => ("RequestExit", "Exited"),
            "Sending" => ("Chat", "World"),
            _ => ("None", flow),
        };
        let captured = matches!(stage, "Pressed(View)" | "Released(View)" | "Slot");
        let capture = if captured { "Captured" } else { "Free" };
        let page = if flow == "World" && panel != "Pause" {
            "None"
        } else {
            panel
        };
        let dpi = f["dpi"].as_f64().context("DPI")?;
        ensure!(dpi > 0. && *self.dpi.get_or_insert(dpi) == dpi);
        ensure!(f["ppp"].as_f64().is_some_and(|p| (p - dpi).abs() < 1e-5));
        records::fields(
            f,
            &json!({
                "present":self.frames,"stage":stage,"flow":flow,"after_flow":next,
                "size":SIZE,"page":page,"after_panel":after,"action":action,"focused":stage!="Focus",
                "capture":capture,"after_capture":capture,"after_editing":after=="Journal",
                "local_error":false,"ready":flow=="World","shutdown_pending":flow=="Stopping",
                "after_shutdown_pending":next=="Stopping"
            }),
        )?;
        layout(f, stage, panel, captured)?;
        if stage == "Look(Survival)" {
            ensure!(
                f["after_focus"] == "沙盒世界",
                "Expected sandbox focus after entering single player"
            );
        } else if stage == "Navigate" {
            ensure!(
                f["focus"] == "沙盒世界" && f["after_focus"] == "生存世界",
                "Expected focus to move from sandbox to survival"
            );
        } else if page == "None" {
            ensure!(f["focus"].is_null() && f["after_focus"].is_null());
        }
        if next != "Exited" {
            ensure!(f["after_consumes"] == (after != "None" || stage == "Closing"));
        }
        let before = scope(&f["scope"])?;
        ensure!(
            before >= self.scope
                && (self.scope == 0 || waiting || stage == "Entering" || before == self.scope)
        );
        self.scope = scope(&f["after_scope"])?;
        ensure!(self.scope >= before);
        if flow == "World" && panel != after {
            ensure!(
                self.scope > before,
                "previous input scope still active after page change"
            );
        }

        let connected = f["connected"].as_bool().context("connection state")?;
        let running = f["local_running"].as_bool().context("local server state")?;
        let base = 3 * (round - 1);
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
                ensure!(!connected && f["source"].is_null());
                ensure!(flow == "Stopping" || !running);
                base + if stage == "Stopping" { 3 } else { 0 }
            }
        };
        ensure!(f["generation"] == generation);
        ensure!(
            generation >= self.generation,
            "session generation regressed"
        );
        self.generation = generation;
        let changed = matches!(action, "StartSurvival" | "Disconnect");
        ensure!(f["after_generation"] == generation + u64::from(changed));
        ensure!(f["after_local_running"] == (changed || running));
        ensure!(f.get("after_source") == Some(if changed { &Value::Null } else { &f["source"] }));
        if flow != "World" {
            ensure!(f.get("authority") == Some(&Value::Null) && f["solid"] == 0);
            if flow == "Home" {
                ensure!(f["columns"] == 0 && f["near"] == 0 && f["pending"] == 0);
            }
        } else if stage != "Entering" {
            ensure!(
                f["columns"] == 49
                    && f["near"] == 392
                    && f["pending"] == 0
                    && number(f, "solid")? > 0
            );
        }
        Ok(())
    }
}
