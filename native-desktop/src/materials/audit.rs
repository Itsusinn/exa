//! 仅用于隔离窗口验收。保留首次合格布局的下一次呈现必须回读的约定。
use super::SurfaceFrame;
use anyhow::{ensure, Context, Result};
use exa_native_client::Flow;
use std::{
    io::Write,
    path::Path,
    time::{Duration, Instant},
};

#[derive(Default)]
pub struct FirstWorld {
    since: Option<Instant>,
    waited: Duration,
    presented: bool,
}

impl FirstWorld {
    pub fn skip(&mut self, world: bool, flow: Flow, ready: bool, armed: bool) -> Result<bool> {
        if !world || flow != Flow::World {
            return Ok(false);
        }
        if ready {
            if let Some(start) = self.since.take() {
                self.waited += start.elapsed();
            }
            return Ok(false);
        }
        ensure!(!armed && !self.presented, "单人验收期间地表材质未就绪");
        self.since.get_or_insert_with(Instant::now);
        Ok(true)
    }

    pub fn presented(&mut self, flow: Flow) {
        if !self.presented && flow == Flow::World {
            self.presented = true;
            eprintln!("单人验收首帧等待照片地表 {:?}", self.waited);
        }
    }
}

impl SurfaceFrame {
    pub fn readback(&self, present: u64, path: &Path) -> Result<()> {
        self.write_record(std::io::stdout().lock(), present, path)
    }

    fn write_record(&self, mut out: impl Write, present: u64, path: &Path) -> Result<()> {
        let png = path
            .file_name()
            .and_then(|s| s.to_str())
            .context("缺少截图文件名")?;
        let record = serde_json::json!({
            "present": present, "png": png, "ready": self.ready,
            "enabled": self.photo > 0, "solid": self.solid,
        });
        writeln!(out, "EXA_MATERIAL_FRAME {record}")?;
        Ok(())
    }
}

#[test]
fn wait_only_before_first_survival_present_and_never_with_an_armed_shot() -> Result<()> {
    use Flow::*;
    let mut gate = FirstWorld::default();
    for flow in [Home, Entering, World, Stopping, Exited] {
        assert!(!gate.skip(false, flow, false, true)?);
        if flow != World {
            assert!(!gate.skip(true, flow, false, false)?);
            gate.presented(flow);
        }
    }
    assert!(gate.skip(true, World, false, true).is_err());
    assert!(gate.skip(true, World, false, false)?);
    let since = gate.since;
    assert!(gate.skip(true, World, false, false)?);
    assert_eq!(since, gate.since);
    assert!(!gate.skip(true, World, true, false)?);
    assert!(gate.since.is_none());
    // 表面超时没有 presented，不能把下一次尝试当成已呈现。
    assert!(gate.skip(true, World, false, false)?);
    assert!(!gate.skip(true, World, true, false)?);
    gate.presented(World);
    gate.presented(Home);
    assert!(gate.skip(true, World, false, false).is_err());
    assert!(!gate.skip(true, World, true, true)?);
    Ok(())
}

#[test]
fn record_uses_basename_and_actual_draws_not_installation() -> Result<()> {
    for photo in [0, 9] {
        let frame = SurfaceFrame {
            ready: true,
            solid: 9,
            photo,
        };
        let mut out = Vec::new();
        frame.write_record(&mut out, 77, Path::new("out/before.png"))?;
        let line = std::str::from_utf8(&out)?;
        assert_eq!(line.lines().count(), 1);
        let json = line.strip_prefix("EXA_MATERIAL_FRAME ").unwrap();
        assert_eq!(
            serde_json::from_str::<serde_json::Value>(json)?,
            serde_json::json!({
                "present":77, "png":"before.png", "ready":true,
                "enabled":photo > 0, "solid":9
            })
        );
    }
    Ok(())
}
