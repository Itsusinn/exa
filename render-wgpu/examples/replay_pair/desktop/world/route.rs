//! The auditor defines the order. Input immediately follows presentation. Repeat only asynchronous waits or readback preparation.
use super::{authority::Ledger, *};

#[path = "frame.rs"]
mod frame;
#[path = "input.rs"]
mod input;

// Stage, page before drawing, page after dispatch and next batch. Check busy frames by connection state.
type Step = (&'static str, &'static str, &'static str, &'static str);
const START: &[Step] = &[
    ("Look(Single)", "Home", "Home", "+单人游戏"),
    ("Pressed(Single)", "Home", "Home", "-单人游戏"),
    ("Released(Single)", "Home", "SinglePlayer", ""),
    ("Look(Survival)", "SinglePlayer", "SinglePlayer", "Tab"),
    ("Navigate", "SinglePlayer", "SinglePlayer", "+生存世界"),
    (
        "Pressed(Survival)",
        "SinglePlayer",
        "SinglePlayer",
        "-生存世界",
    ),
    ("Released(Survival)", "SinglePlayer", "Busy", ""),
];
const PLAY: &[Step] = &[
    ("Entering", "None", "None", "+视角"),
    ("Pressed(View)", "None", "None", "-视角"),
    ("Released(View)", "None", "None", "Digit(9)"),
    ("Slot", "None", "None", "Tab"),
    ("Inventory", "None", "Inventory", ""),
    ("Look(Body)", "Inventory", "Inventory", "+身体  B"),
    ("Pressed(Body)", "Inventory", "Inventory", "-身体  B"),
    ("Released(Body)", "Inventory", "Body", ""),
    ("Look(Bag)", "Body", "Body", "+返回背包  B"),
    ("Pressed(Bag)", "Body", "Body", "-返回背包  B"),
    ("Released(Bag)", "Body", "Inventory", ""),
    ("Look(Craft)", "Inventory", "Inventory", "+随身制作  C"),
    ("Pressed(Craft)", "Inventory", "Inventory", "-随身制作  C"),
    ("Released(Craft)", "Inventory", "Craft", ""),
    ("Look(Back)", "Craft", "Craft", "+返回背包"),
    ("Pressed(Back)", "Craft", "Craft", "-返回背包"),
    ("Released(Back)", "Craft", "Inventory", ""),
    ("Look(Journal)", "Inventory", "Inventory", "+行动记录与聊天"),
    (
        "Pressed(Journal)",
        "Inventory",
        "Inventory",
        "-行动记录与聊天",
    ),
    ("Released(Journal)", "Inventory", "Journal", ""),
    ("Journal", "Journal", "Journal", "preedit"),
    ("Composing", "Journal", "Journal", "commit"),
    ("Committed", "Journal", "Journal", "w"),
    ("Holding", "Journal", "Journal", "7"),
    ("Draft", "Journal", "Journal", "Enter"),
    ("Sending", "Journal", "Journal", ""),
    ("Echo", "Journal", "Journal", "Escape"),
    ("Closing", "Journal", "None", ""),
    ("Resume", "None", "None", "Escape"),
];
const STOP: &[Step] = &[
    ("Look(Home)", "Pause", "Pause", "+返回主菜单"),
    ("Pressed(Home)", "Pause", "Pause", "-返回主菜单"),
    ("Released(Home)", "Pause", "Busy", ""),
    ("Stopping", "Home", "Home", ""),
];
const EXIT: &[Step] = &[
    ("Look(Exit)", "Home", "Home", "+退出游戏"),
    ("Pressed(Exit)", "Home", "Home", "-退出游戏"),
    ("Released(Exit)", "Home", "None", ""),
];

fn shot(stage: &str, round: u64) -> Option<&'static str> {
    Some(match stage {
        "Entering" if round == 1 => SHOTS[0],
        "Look(Body)" => SHOTS[1],
        "Look(Bag)" => SHOTS[2],
        "Look(Back)" => SHOTS[3],
        "Echo" => SHOTS[4],
        "Entering" => SHOTS[5],
        _ => return None,
    })
}

#[derive(Default)]
struct Trace {
    us: u64,
    frames: u64,
    batches: u64,
    scope: u64,
    generation: u64,
    ledger: Ledger,
    shots: Value,
    stops: Vec<Value>,
    os: usize,
    dpi: Option<f64>,
}

impl Trace {
    fn next(&mut self, rows: &mut impl Iterator<Item = Result<Value>>) -> Result<Value> {
        loop {
            let mut row = rows.next().context("premature end of records")??;
            ensure!(row.as_object().is_some_and(|o| o.len() == 2));
            let us = number(&row, "us")?;
            ensure!((self.us..90_000_000).contains(&us), "invalid timing");
            self.us = us;
            let data = row["data"].take();
            if data.as_object().is_some_and(|o| o.len() == 1)
                && (data["os_focus"].is_boolean()
                    || data["os_dpi"].as_f64().is_some_and(|d| d > 0.)
                    || serde_json::from_value::<[u32; 2]>(data["os_size"].clone())
                        .is_ok_and(|s| s == SIZE || self.frames == 0 && s.iter().all(|&x| x > 0)))
            {
                self.os += 1;
                ensure!(self.os <= 4096);
                continue;
            }
            return Ok(data);
        }
    }

    fn step(&mut self, rows: &mut impl Iterator<Item = Result<Value>>, step: Step) -> Result<()> {
        let (stage, _, _, event) = step;
        let round = self.stops.len() as u64 + 1;
        let png = shot(stage, round);
        let mut armed = false;
        loop {
            let f = self.next(rows)?;
            self.frames += 1;
            self.frame(&f, step, round)?;
            let expected = png.filter(|_| armed);
            ensure!(f["readback"] == armed && f.get("png") == Some(&json!(expected)));
            let ready = match f["flow"].as_str() {
                Some("Entering" | "Stopping") => false,
                Some("World") => self.ledger.observe(&f, stage, round)?,
                _ => true,
            };
            if let Some(name) = expected {
                ensure!(ready && f["near"] == 392 && f["columns"] == 49 && f["pending"] == 0);
                ensure!(number(&f, "solid")? > 0);
                self.shots[name] = json!({"present":self.frames,"ppp":f["ppp"],
                    "labels":f["layout"]["labels"],"slot":f["authority"]["slot"],
                    "tick":f["authority"]["tick"],"ack":f["authority"]["ack"],
                    "source":f["source"],"generation":f["generation"],"solid":f["solid"]});
            } else if ready && png.is_some() {
                armed = true;
                continue;
            } else if !ready {
                continue;
            }
            if stage == "Stopping" {
                let bytes = number(&f, "manifest_bytes")?;
                ensure!((13..1 << 20).contains(&bytes));
                ensure!(f["identity_same"] == true && f["lock_released"] == true);
                self.stops
                    .push(json!({"present":self.frames,"manifest_bytes":bytes}));
            }
            if !event.is_empty() {
                let batch = self.next(rows)?;
                self.batches += 1;
                self.input(&f, &batch, event)?;
            }
            return Ok(());
        }
    }
}

pub(super) fn timeline(
    mut rows: impl Iterator<Item = Result<Value>>,
    result: &Value,
    report: &Value,
) -> Result<Value> {
    let pid = number(report, "pid")?;
    ensure!((1..=u32::MAX as u64).contains(&pid));
    records::fields(
        report,
        &json!({"window_pid":pid,"exit":0,"window_exit":0,
        "timeout":false,"host":"wgpu","mode":"native-world","profile":PROFILE,"adapter":ADAPTER}),
    )?;
    let desktop = report["desktop"].as_str().context("desktop name")?;
    ensure!(desktop
        .strip_prefix("exa-r10-")
        .is_some_and(|s| s.len() == 32 && s.bytes().all(|b| matches!(b,b'0'..=b'9'|b'a'..=b'f'))));
    let mut t = Trace::default();
    ensure!(t.next(&mut rows)? == json!({"pid":pid,"input":"virtual","desktop":desktop}));
    let gpu = t.next(&mut rows)?;
    records::fields(
        &gpu,
        &json!({"adapter":ADAPTER,"kind":"DiscreteGpu","backend":"Vulkan"}),
    )?;
    ensure!(gpu.as_object().is_some_and(|m| m.len() == 5));
    for key in ["driver", "driver_info"] {
        ensure!(gpu[key]
            .as_str()
            .is_some_and(|s| !s.is_empty() && s.len() <= 256));
    }

    let focus = [("Focus", "Home", "Home", "focus")];
    let reopen = [("Entering", "None", "None", "Escape")];
    for &step in [&focus[..], START, PLAY, STOP, START, &reopen, STOP, EXIT]
        .into_iter()
        .flatten()
    {
        t.step(&mut rows, step).with_context(|| {
            format!("{}, presentation {}, input {}", step.0, t.frames, t.batches)
        })?;
    }
    let last = t.us;
    let done = t.next(&mut rows)?;
    ensure!(
        rows.next().is_none() && &done == result,
        "end record and result disagree"
    );
    let elapsed = number(result, "elapsed_ms")?;
    ensure!((last / 1000..=t.us / 1000).contains(&elapsed));
    ensure!(t.ledger.echo.is_some() && t.stops.len() == 2 && t.batches <= 64);
    ensure!(
        done == json!({"desktop":desktop,"profile":PROFILE,"passed":true,
        "controller":"Exited","presented":t.frames,"elapsed_ms":elapsed,"readbacks":SHOTS,
        "system_input":false,"scanout_verified":false,"batches":t.batches,"stops":2,
        "manifest_bytes":t.stops[1]["manifest_bytes"],"identity_same":true,
        "connected":false,"local_running":false,"shutdown_pending":false,"local_error":false})
    );
    Ok(
        json!({"gpu":gpu,"os_events":t.os,"shots":t.shots,"stops":t.stops,
        "echo_turn":t.ledger.echo,"presented":t.frames,"batches":t.batches,"elapsed_ms":elapsed}),
    )
}
