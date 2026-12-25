//! Stream records to avoid retaining a parsed tree for 64 MiB of events.
use super::*;

pub(super) struct Stream<'a> {
    lines: std::str::SplitTerminator<'a, char>,
    pub us: u64,
    os: usize,
    pub frames: u64,
    pub batches: u64,
    shots: usize,
}

impl<'a> Stream<'a> {
    pub fn new(bytes: &'a [u8]) -> Result<Self> {
        ensure!(bytes.len() <= 64 << 20 && bytes.ends_with(b"\n"));
        Ok(Self {
            lines: std::str::from_utf8(bytes)?.split_terminator('\n'),
            us: 0,
            os: 0,
            frames: 0,
            batches: 0,
            shots: 0,
        })
    }

    fn next(&mut self) -> Result<Value> {
        loop {
            let line = self.lines.next().context("premature end of events")?;
            ensure!(line.len() <= 16384, "event line too long");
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
        let pid = number(report, "pid")?;
        ensure!((1..=u32::MAX as u64).contains(&pid));
        records::fields(
            report,
            &json!({"window_pid":pid,"exit":0,"window_exit":0,"timeout_seconds":240,
            "timeout":false,"host":"wgpu","mode":"native-utility","profile":PROFILE,
            "adapter":ADAPTER}),
        )?;
        let desktop = report["desktop"].as_str().context("desktop name")?;
        let id = desktop
            .strip_prefix("exa-r10-")
            .context("desktop is not isolated")?;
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
        ensure!(frame["present"] == self.frames && frame["stage"] == stage);
        ensure!(frame["size"] == json!(SIZE) && frame["readback"] == armed);
        let png = frame.get("png").context("missing readback field")?;
        if armed {
            let hash = frame["rgba_sha256"]
                .as_str()
                .context("missing same-frame pixel digest")?;
            ensure!(hash.len() == 64 && hash.bytes().all(|b| matches!(b,b'0'..=b'9'|b'a'..=b'f')));
            let name = *SHOTS.get(self.shots).context("unexpected readback")?;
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

    pub fn batch(&mut self, check: impl FnOnce(&Value) -> Result<Value>) -> Result<()> {
        let actual = self.next()?;
        let mut expected = check(&actual)?;
        self.batches += 1;
        ensure!(self.batches <= 256);
        expected["batch"] = json!(self.batches);
        expected["after_present"] = json!(self.frames);
        let preset = matches!(
            expected["target"].as_str(),
            Some("64 份" | "+1" | "确认排空")
        );
        if let Some(point) = expected.get_mut("pixel") {
            let [x, y] = serde_json::from_value::<[f64; 2]>(point.clone())?;
            let [u, v] = serde_json::from_value::<[f64; 2]>(actual["pixel"].clone())?;
            ensure!((x - u).abs() < 0.0002 && (y - v).abs() < 0.0002);
            if preset {
                // Input uses f32. Hover and press must agree to the pixel after identical centre rounding.
                ensure!([x as f32, y as f32] == [u as f32, v as f32]);
            }
            *point = actual["pixel"].clone();
        }
        ensure!(
            actual == expected,
            "input batch, position or contents differ"
        );
        Ok(())
    }

    pub fn finish(mut self, result: &Value, desktop: &Value, stops: &[Value]) -> Result<Value> {
        ensure!(self.shots == SHOTS.len() && stops.len() == 2);
        let last = self.us;
        let done = self.next()?;
        ensure!(self.lines.next().is_none() && &done == result);
        let elapsed = number(result, "elapsed_ms")?;
        ensure!((last / 1000..=self.us / 1000).contains(&elapsed));
        ensure!(
            done == json!({"desktop":desktop,"profile":PROFILE,"passed":true,
            "controller":"Exited","presented":self.frames,"elapsed_ms":elapsed,"readbacks":SHOTS,
            "system_input":false,"scanout_verified":false,"batches":self.batches,"stops":2,
            "manifest_bytes":stops[1]["manifest_bytes"],"identity_same":true,"requests":8,"receipts":8,
            "connected":false,"local_running":false,"shutdown_pending":false,"local_error":false})
        );
        Ok(json!({"os_events":self.os,"presented":self.frames,
            "batches":self.batches,"elapsed_ms":elapsed}))
    }
}
