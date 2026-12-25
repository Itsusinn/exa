//! Stream the event log to avoid expanding 128 MiB into a resident JSON tree.
use super::*;

#[derive(Clone)]
pub(super) struct Stream<'a> {
    lines: std::str::SplitTerminator<'a, char>,
    pub us: u64,
    os: usize,
    pub frames: u64,
    pub batches: u64,
    shots: usize,
    operation: bool,
}

impl<'a> Stream<'a> {
    pub fn new(bytes: &'a [u8]) -> Result<Self> {
        ensure!(bytes.len() <= 128 << 20 && bytes.ends_with(b"\n"));
        Ok(Self {
            lines: std::str::from_utf8(bytes)?.split_terminator('\n'),
            us: 0,
            os: 0,
            frames: 0,
            batches: 0,
            shots: 0,
            operation: false,
        })
    }

    pub fn operation(bytes: &'a [u8]) -> Result<Self> {
        Ok(Self {
            operation: true,
            ..Self::new(bytes)?
        })
    }

    fn contract(&self) -> (&'static str, &'static str, &'static [&'static str]) {
        if self.operation {
            ("native-operation", operation::PROFILE, &operation::SHOTS)
        } else {
            ("native-station", PROFILE, &SHOTS)
        }
    }

    pub fn peek(&self) -> Result<Value> {
        let mut copy = self.clone();
        copy.next()
    }

    fn next(&mut self) -> Result<Value> {
        loop {
            let line = self.lines.next().context("premature end of events")?;
            ensure!(
                line.len() < 32768 && !line.contains('\r'),
                "event line exceeds limit"
            );
            let mut row = records::parse(line)?;
            ensure!(row.as_object().is_some_and(|m| m.len() == 2));
            let us = number(&row, "us")?;
            ensure!((self.us..210_000_000).contains(&us));
            self.us = us;
            let data = row.get_mut("data").context("missing event data")?.take();
            let fields = data.as_object().context("invalid event format")?;
            if fields.len() != 1 {
                return Ok(data);
            }
            ensure!(
                data["os_focus"].is_boolean()
                    || data["os_dpi"].as_f64().is_some_and(|d| d > 0.)
                    || serde_json::from_value::<[u32; 2]>(data["os_size"].clone())
                        .is_ok_and(|s| s == SIZE || self.frames == 0 && s.iter().all(|&x| x > 0))
            );
            self.os += 1;
            ensure!(self.os <= 4096);
        }
    }

    pub fn startup(&mut self, report: &Value) -> Result<Value> {
        let (mode, profile, _) = self.contract();
        let pid = number(report, "pid")?;
        ensure!((1..=u32::MAX as u64).contains(&pid));
        records::fields(
            report,
            &json!({"window_pid":pid,"exit":0,"window_exit":0,"timeout_seconds":240,
            "timeout":false,"host":"wgpu","mode":mode,"profile":profile,
            "adapter":ADAPTER}),
        )?;
        let desktop = report["desktop"].as_str().context("missing desktop name")?;
        let id = desktop
            .strip_prefix("exa-r10-")
            .context("unexpected desktop name")?;
        ensure!(id.len() == 32 && id.bytes().all(|b| matches!(b,b'0'..=b'9'|b'a'..=b'f')));
        ensure!(self.next()? == json!({"pid":pid,"input":"virtual","desktop":desktop}));
        let gpu = self.next()?;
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
        Ok(gpu)
    }

    pub fn present(&mut self, stage: &str, shot: Option<&str>) -> Result<Value> {
        let armed = shot.is_some();
        let frame = self.next()?;
        self.frames += 1;
        ensure!(
            frame["present"] == self.frames && frame["stage"] == stage,
            "expected present {} {stage}, got {} {} batch {}",
            self.frames,
            frame["present"],
            frame["stage"],
            frame["batch"]
        );
        ensure!(frame["size"] == json!(SIZE) && frame["readback"] == armed);
        let png = frame.get("png").context("missing readback field")?;
        if armed {
            let hash = frame["rgba_sha256"]
                .as_str()
                .context("missing frame digest")?;
            ensure!(hash.len() == 64 && hash.bytes().all(|b| matches!(b,b'0'..=b'9'|b'a'..=b'f')));
            let name = *self
                .contract()
                .2
                .get(self.shots)
                .context("unexpected readback")?;
            ensure!(png == name && shot == Some(name));
            ensure!(frame["surface_ready"] == true);
            ensure!(frame["near"] == 392 && frame["columns"] == 49 && frame["pending"] == 0);
            ensure!(number(&frame, "solid")? > 0 && number(&frame["authority"], "ack")? > 0);
            self.shots += 1;
        } else {
            ensure!(png.is_null() && frame.get("rgba_sha256").is_none());
        }
        Ok(frame)
    }

    pub fn batch(&mut self, mut expected: Value) -> Result<()> {
        self.batches += 1;
        ensure!(self.batches <= 2048);
        expected["batch"] = json!(self.batches);
        expected["after_present"] = json!(self.frames);
        ensure!(
            self.next()? == expected,
            "input batch does not match the action"
        );
        Ok(())
    }

    pub fn finish(mut self, result: &Value, desktop: &Value, stops: &[Value]) -> Result<Value> {
        let (_, profile, shots) = self.contract();
        ensure!(self.shots == shots.len() && stops.len() == 2);
        let last = self.us;
        let done = self.next()?;
        ensure!(self.lines.next().is_none() && &done == result);
        let elapsed = number(result, "elapsed_ms")?;
        ensure!((last / 1000..=self.us / 1000).contains(&elapsed));
        let mut expected = json!({"desktop":desktop,"profile":profile,"passed":true,
            "controller":"Exited","presented":self.frames,"elapsed_ms":elapsed,"readbacks":shots,
            "system_input":false,"scanout_verified":false,"batches":self.batches,"stops":2,
            "manifest_bytes":stops[1]["manifest_bytes"],"identity_same":true,
            "connected":false,"local_running":false,"shutdown_pending":false,"local_error":false});
        if self.operation {
            expected["requests"] = json!(9);
            expected["needs"] = json!(3);
            expected["marks"] = json!(25);
        } else {
            expected["requests"] = json!(15);
            expected["receipts"] = json!(15);
            expected["placements"] = json!(15);
        }
        ensure!(done == expected, "Unexpected result fields");
        Ok(json!({"os_events":self.os,"presented":self.frames,
            "batches":self.batches,"elapsed_ms":elapsed}))
    }
}
