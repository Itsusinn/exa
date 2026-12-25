//! Exercise the full audit without creating runtime evidence.
use super::{state::tests::frame, *};

#[derive(Default)]
struct Stream {
    events: Vec<Value>,
    frames: usize,
    batches: usize,
    shots: usize,
    source: u64,
    action: Option<&'static str>,
    authority: Value,
}

impl Stream {
    fn present(&mut self, stage: &str, panel: &str) -> &mut Value {
        self.frames += 1;
        let world = !self.authority.is_null();
        let action = self.action.take().unwrap_or("None");
        let mut a = self.authority.clone();
        if world {
            a["player"] = json!(1);
            a["tick"] = json!(self.frames);
        }
        let mut boxes = json!({});
        for name in [
            "single", "survival", "free", "home", "quit", "finish", "spawn",
        ]
        .into_iter()
        .chain(LABELS.iter().flat_map(|labels| labels.iter().copied()))
        {
            boxes[name] = json!([20, 20, 80, 40]);
        }
        if self.source == 2 {
            boxes["rested"] = Value::Null;
        }
        self.events.push(json!({"present":self.frames,"stage":stage,"size":[1280,800],
            "flow":if world{"World"}else{"Home"},"generation":self.source,"source":self.source,
            "action":action,"connected":world,"running":world,"shutdown":false,"bags":0,
            "authority":a,"dpi":1.25,"hand":0,"png":null,"rgba":null,"after_panel":panel,
            "ready":world,"solid":100,"pending":0,"near":392,"columns":49,"capture":"Free",
            "layout":{"panel":panel,"editing":panel=="Journal","consumes":panel!="None","boxes":boxes}}));
        self.events.last_mut().unwrap()
    }
    fn input(&mut self, mut e: Value, next: Option<&'static str>) {
        self.batches += 1;
        e["batch"] = json!(self.batches);
        e["after_present"] = json!(self.frames);
        if e["capture"].is_null() {
            e["capture"] = json!("Free");
        }
        self.events.push(e);
        self.action = next;
    }
    fn shot(&mut self) {
        let i = self.shots;
        for saved in [false, true] {
            let r = self.present(STAGES[i], if i < 2 { "None" } else { "Body" });
            if i < 2 {
                r["capture"] = json!("Captured");
                r["hand"] = json!(1);
            }
            if saved {
                r["png"] = json!(SHOTS[i]);
                r["rgba"] = json!(format!("{i:064x}"));
            }
        }
        self.shots += 1;
    }
    fn key(&mut self, key: &str, panel: &str) {
        let common = matches!(key, "Escape" | "Slash") || panel == "Journal";
        let action = match (key, panel) {
            ("Enter", "Journal") => Some("Spawn"),
            ("Arrow(Up)" | "Enter", "Body") => Some("Items"),
            _ => None,
        };
        self.input(
            json!({"virtual":if common{"key"}else{"aid-key"},"key":key,
            "edges":["down","up"],"ui_consumed":panel!="None"}),
            action,
        );
    }
    fn click(&mut self, name: &str) {
        let view = name == "view";
        let pos = if view { [640, 400] } else { [50, 30] };
        let capture = if view { "Captured" } else { "Free" };
        let (stage, action) = match name {
            "single" => ("Survival", None),
            "survival" => ("Enter", Some("Survival")),
            "view" if self.shots == 0 => ("Alive", None),
            "view" => ("Aid(Jump)", None),
            "rest" => ("Aid(Rest)", Some("Items")),
            "finish" => ("Aid(Rested)", Some("Items")),
            "home" => ("Stop", Some("Disconnect")),
            "quit" => ("Done", Some("Exit")),
            _ => unreachable!(),
        };
        self.input(json!({"virtual":"hover","target":name,"pixel":pos}), None);
        self.present(stage, "None");
        self.input(
            json!({"virtual":"left-down","target":name,"pixel":pos,
            "handled":!view,"ui_consumed":!view,"capture":capture}),
            None,
        );
        self.present(stage, "None");
        self.input(
            json!({"virtual":"left-up","target":name,"capture":capture}),
            action,
        );
        self.present(stage, "None");
    }
    fn enter(&mut self) {
        self.present("Single", "Home");
        self.click("single");
        self.present("Survival", "SinglePlayer");
        self.click("survival");
        self.source += 1;
        self.authority = if self.source == 1 {
            frame(0, 0, 0, false)
        } else {
            frame(0, 0, 12, true)
        };
        self.present("Enter", "None");
    }
    fn pause(&mut self, stage: &str) {
        self.key("Tab", "Body");
        self.present(stage, "None");
        self.key("Escape", "None");
        self.present("Pause", "Pause");
        self.click("home");
        self.authority = Value::Null;
        self.present("Stop", "Home")["manifest_bytes"] = json!(512);
    }
    fn body(&mut self, stage: &str, next: &str) {
        self.key("Tab", "None");
        self.present(stage, "Inventory");
        self.key("B", "Inventory");
        self.present(next, "Body");
        self.key("Arrow(Up)", "Body");
    }
    fn treat(&mut self, stage: &str, id: u64, ticks: u64) {
        self.key("Enter", "Body");
        self.present(stage, "Body");
        self.authority = frame(id, ticks, 16, false);
    }
    fn record() -> Self {
        let mut s = Self::default();
        s.present("Focus", "Home");
        s.input(json!({"virtual":"focus"}), None);
        s.enter();
        s.present("Acquire", "None");
        s.click("view");
        s.shot();
        s.present("Approach", "None")["capture"] = json!("Captured");
        s.input(json!({"virtual":"travel","walk_jump":true,"capture":"Captured","attack":false,
            "aim":{"virtual":"motion","eye":[0,0,0],"point":[0,0,-1],"yaw":0,"pitch":0,"dx":0,"dy":0}}),None);
        s.authority = frame(0, 0, 16, false);
        let hit = s.present("Approach", "None");
        hit["particles"] = json!(3);
        hit["capture"] = json!("Captured");
        s.input(json!({"virtual":"travel","walk_jump":false,"capture":"Captured","attack":false,"aim":null}),None);
        s.shot();
        s.key("Slash", "None");
        s.present("Aid(Type)", "Journal");
        s.input(json!({"virtual":"spawn","text":"spawn"}), None);
        s.present("Aid(Draft)", "Journal");
        s.key("Enter", "Journal");
        s.present("Aid(Submit)", "Journal");
        s.key("Escape", "Journal");
        s.present("Aid(Return)", "None");
        s.body("Aid(Bag)", "Aid(Select)");
        s.present("Aid(Triage)", "Body");
        s.shot();
        s.treat("Aid(First)", 1, 89);
        s.present("Aid(First)", "Body");
        s.treat("Aid(Cancel)", 2, 0);
        s.shot();
        s.treat("Aid(Second)", 3, 87);
        s.present("Aid(Second)", "Body");
        s.key("Tab", "Body");
        s.present("Aid(Close)", "None");
        s.click("view");
        for (stage, pressed) in [("Aid(Jump)", true), ("Aid(Air)", false)] {
            if !pressed {
                s.authority = frame(3, 0, 16, false);
                s.authority["grounded"] = json!(false);
            }
            s.present(stage, "None")["capture"] = json!("Captured");
            s.input(
                json!({"virtual":"jump","capture":"Captured","pressed":pressed}),
                None,
            );
        }
        s.authority["grounded"] = json!(true);
        s.present("Aid(Land)", "None");
        s.body("Aid(Again)", "Aid(Choose)");
        s.present("Aid(Interrupted)", "Body");
        s.shot();
        s.treat("Aid(Progress)", 4, 72);
        s.shot();
        s.authority = frame(4, 0, 16, true);
        s.shot();
        s.click("rest");
        s.authority = frame(5, 0, 16, true);
        s.present("Aid(Rest)", "Body");
        s.authority = frame(5, 0, 12, true);
        s.present("Aid(Rest)", "Body");
        s.click("finish");
        s.authority = frame(6, 0, 12, true);
        s.shot();
        s.pause("Aid(Pause)");
        s.enter();
        s.key("Tab", "None");
        s.present("Aid(Reopen)", "Inventory");
        s.key("B", "Inventory");
        s.shot();
        s.pause("Aid(CloseBody)");
        s.present("Exit", "Home");
        s.click("quit");
        s
    }
    fn audit(&self) -> Result<Value> {
        let desktop = "exa-r10-0123456789abcdef0123456789abcdef";
        let report = json!({"pid":17,"desktop":desktop,"window_pid":17,"exit":0,"window_exit":0,
            "timeout_seconds":240,"timeout":false,"host":"wgpu","mode":"native-aid",
            "profile":PROFILE,"adapter":ADAPTER});
        let result = json!({"controller":"Exited","desktop":desktop,"passed":true,"system_input":false,
            "scanout_verified":false,"readbacks":SHOTS,"presented":self.frames,"batches":self.batches,
            "profile":PROFILE,"stops":2,"elapsed_ms":50000,"manifest_bytes":512});
        let start = [
            json!({"pid":17,"desktop":desktop,"input":"virtual"}),
            json!({"adapter":ADAPTER,"kind":"DiscreteGpu","backend":"Vulkan"}),
        ];
        let mut raw = Vec::new();
        for (us, data) in start
            .iter()
            .chain(&self.events)
            .chain([&result])
            .enumerate()
        {
            serde_json::to_writer(&mut raw, &json!({"us":us,"data":data}))?;
            raw.push(b'\n');
        }
        timeline(&raw, &result, &report)
    }
}

#[test]
fn two_sessions_require_the_original_gestures_receipts_and_readbacks() -> Result<()> {
    let mut s = Stream::record();
    ensure!(s.audit()?["shots"].as_array().unwrap().len() == 9);
    for (field, needle, path, bad) in [
        ("virtual", "left-down", "/handled", json!(false)),
        ("virtual", "jump", "/pressed", json!(false)),
        ("virtual", "travel", "/aim/dx", json!(3)),
        ("action", "Spawn", "/action", json!("None")),
        (
            "png",
            "progress.png",
            "/authority/care/dressing/0",
            json!(3),
        ),
        ("png", "wrapped.png", "/authority/revision", json!(0)),
        ("png", "reopened.png", "/source", json!(1)),
        (
            "png",
            "reopened.png",
            "/layout/boxes/rested",
            json!([20, 20, 80, 40]),
        ),
    ] {
        let i = s.events.iter().position(|v| v[field] == needle).unwrap();
        let old = s.events[i].clone();
        *s.events[i].pointer_mut(path).unwrap() = bad;
        assert!(s.audit().is_err());
        s.events[i] = old;
    }
    Ok(())
}

#[test]
fn visible_contrast_is_checked_in_each_label() -> Result<()> {
    let mut pixels = vec![0; 1280 * 800 * 4];
    let mut boxes = json!({});
    for (i, key) in LABELS[2].iter().enumerate() {
        let x = i * 40;
        boxes[key] = json!([x, 0, x + 32, 20]);
        let color = match *key {
            "cut" => [250, 153, 132, 255],
            "treat" => [226, 183, 114, 255],
            _ => [241, 240, 233, 255],
        };
        for y in 0..10 {
            for col in x..x + 20 {
                let j = 4 * (1280 * y + col);
                pixels[j..j + 4].copy_from_slice(&color);
            }
        }
    }
    body_pixels(2, &pixels, &boxes)?;
    boxes["cut"] = boxes["body"].clone();
    assert!(body_pixels(2, &pixels, &boxes).is_err());
    Ok(())
}
