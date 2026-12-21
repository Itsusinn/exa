//! 仅供 window-check 的供水供电实窗路线。外层负责桌面与 Job，子进程只走生产菜单。
mod authority;
pub(in crate::check) mod fixture;
use super::industry::{Batch, Drawing};
mod layout;
mod route;
#[cfg(test)]
mod tests;

use super::{menu::input::NoPointer, world::Guard, Check, Controls, Presented, Startup, Window};
use crate::{keys::Keys, ui::Overlay};
use anyhow::{ensure, Context, Result};
use authority::{Sample, Status};
use exa_native_client::{input::Mode, Flow};
pub(crate) use layout::Layout;
use route::{Click, Page, Route, Stage, SHOTS};
use serde_json::{json, Value};
use std::{fs::File, path::Path};
use winit::dpi::PhysicalSize;

const PROFILE: &str = "exa-native-utility-v1";

pub(super) struct Driver {
    pub startup: Startup,
    guard: Guard,
    route: Route,
    keys: Keys,
    batches: u64,
    bytes: usize,
}

impl Driver {
    pub fn open(path: &Path) -> Result<Self> {
        let guard = Guard::open_utility(path)?;
        let startup = guard.startup()?;
        ensure!(startup.paths.world(true) == path.parent().unwrap().join("user/world3d.bin"));
        Ok(Self {
            startup,
            guard,
            route: Route::default(),
            keys: Keys::default(),
            batches: 0,
            bytes: 0,
        })
    }

    pub fn account(&mut self, length: usize) -> Result<()> {
        ensure!(length <= 16384 && self.bytes + length < 64 * 1024 * 1024);
        self.bytes += length + 1;
        Ok(())
    }

    pub fn shot(&self) -> Option<&'static str> {
        self.route.shot
    }

    fn action(&mut self, c: &Controls, ui: &Overlay) -> Result<&'static str> {
        let route = &self.route;
        ensure!(c.mode == Mode::Virtual && (c.focused || route.stage == Stage::Focus));
        let f = c.game.frame();
        ensure!(!f.demo && !f.local_error && (!f.connected || f.local_running));
        self.guard.verify(true)?;
        let action = route.action(
            &self.startup,
            ui.output.action.as_ref(),
            ui.check_request(),
            ui.utility.panel,
        )?;
        match route.click {
            Some(Click::Up("生存世界")) => {
                ensure!(f.flow == Flow::Home);
                if route.stops == 0 {
                    self.guard.boundary(false)?;
                    self.guard.identity()?;
                } else {
                    self.guard.stopped(false)?;
                }
            }
            Some(Click::Up("返回主菜单")) => ensure!(f.flow == Flow::World),
            Some(Click::Up("退出游戏")) => ensure!(f.flow == Flow::Home),
            _ => {}
        }
        Ok(action)
    }

    pub fn report(&mut self, c: &Controls, report: &mut Value) -> Result<()> {
        let f = c.game.frame();
        ensure!(self.route.stage == Stage::Done && self.route.stops == 2);
        ensure!(self.route.saved == SHOTS.len() && self.route.shot.is_none());
        ensure!(f.flow == Flow::Exited && !f.local_error && !f.connected && !f.world.ready);
        ensure!(!f.local_running && !f.shutdown_pending && f.frontier_source.is_none());
        let bytes = self.guard.stopped(false)?;
        ensure!(self.route.book.requests == 8 && self.route.book.receipts == 8);
        report["profile"] = json!(PROFILE);
        report["readbacks"] = json!(SHOTS);
        report["batches"] = json!(self.batches);
        report["stops"] = json!(self.route.stops);
        report["manifest_bytes"] = json!(bytes);
        report["identity_same"] = json!(true);
        report["requests"] = json!(self.route.book.requests);
        report["receipts"] = json!(self.route.book.receipts);
        report["connected"] = json!(f.connected);
        report["local_running"] = json!(f.local_running);
        report["shutdown_pending"] = json!(f.shutdown_pending);
        report["local_error"] = json!(f.local_error);
        ensure!(serde_json::to_vec_pretty(report)?.len() <= 8192);
        Ok(())
    }
}

fn bind_pixels(row: &mut Value, saved: bool, digest: Option<&str>) -> Result<()> {
    ensure!(saved == digest.is_some());
    if let Some(hash) = digest {
        ensure!(hash.len() == 64 && hash.bytes().all(|b| matches!(b, b'0'..=b'9' | b'a'..=b'f')));
        row["rgba_sha256"] = json!(hash);
    }
    Ok(())
}

impl Check {
    pub fn utility_failed(&mut self, c: &Controls, count: u64) {
        let Some(driver) = &self.utility else { return };
        if driver.guard.verify(true).is_err() {
            return;
        }
        let f = c.game.frame();
        let row = json!({"passed":false,"profile":PROFILE,"stage":driver.route.name(),
            "controller":format!("{:?}",f.flow),"presented":count,"batches":driver.batches,
            "elapsed_ms":self.start.elapsed().as_millis(),"connected":f.connected,
            "local_running":f.local_running,"shutdown_pending":f.shutdown_pending,"local_error":f.local_error});
        let _ = self.log(row.clone());
        if let Ok(file) = File::create_new(self.out.join("result.json")) {
            let _ = serde_json::to_writer_pretty(file, &row);
        }
    }

    pub fn utility_presented(
        &mut self,
        window: &Window,
        c: &mut Controls,
        frame: &Presented,
        ui: Overlay,
        count: u64,
    ) -> Result<bool> {
        let driver = self.utility.as_mut().context("缺少供水供电实窗驱动")?;
        let action = driver.action(c, &ui)?;
        let dpi = window.scale_factor();
        let ppp = ui.output.full.pixels_per_point;
        ensure!(frame.size == [1280, 800] && window.inner_size() == PhysicalSize::new(1280, 800));
        ensure!(dpi.is_finite() && dpi > 0. && ppp.is_finite() && ppp > 0.);
        let confirmation = c.game.utility_panel().and_then(|panel| {
            panel
                .confirmation
                .map(|v| (v.confirm, v.summary.to_owned()))
        });
        let f = c.game.frame();
        ensure!(frame.flow == f.flow);
        if f.flow == Flow::Home {
            ensure!(ui.menu_drawn && frame.landscape_seconds.is_some() && frame.solid == 0);
            ensure!(!f.connected && !f.local_running && !f.shutdown_pending && !f.world.ready);
            ensure!(f.frontier_source.is_none() && f.world.log.is_empty() && !c.ui.editing());
            ensure!(ui.drawing.devices == 0 && ui.drawing.glyphs == 0);
            ensure!(c.game.design().is_none() && c.game.inspection().is_none());
        }
        let sample = (frame.flow == Flow::World)
            .then(|| Sample::read(&c.game))
            .transpose()?;
        if driver.route.stage == Stage::Enter && sample.is_some() && frame.scene.ready(false) {
            driver.guard.identity()?;
        }
        let stage = driver.route.name();
        let png = if frame.saved { driver.shot() } else { None };
        if let Some(summary) = &ui.utility.summary {
            ensure!(confirmation.as_ref().is_some_and(|v| &v.1 == summary));
        }
        let utility = json!({
            "drawing":ui.drawing.record(),"target":sample.as_ref().and_then(|s|s.target),
            "inspection":sample.as_ref().and_then(|s|s.inspection),
            "selected":ui.utility.selected,"amount":ui.utility.amount,
            "confirmation":confirmation.as_ref().map(|v|&v.1),"exact":ui.utility.exact,
            "details":ui.utility.has("收起详情"),"ticket_same":confirmation.as_ref().is_some_and(|v|driver.route.ticket==Some(v.0))
        });
        let mut row = json!({
            "present":count,"size":frame.size,"dpi":dpi,"ppp":ppp,"stage":stage,
            "flow":format!("{:?}",f.flow),"generation":f.generation,"source":f.frontier_source,
            "scope":format!("{:?}",f.scope),"ready":f.world.ready,"connected":f.connected,
            "local_running":f.local_running,"shutdown_pending":f.shutdown_pending,"local_error":f.local_error,
            "layout":ui.utility.record(),"page":format!("{:?}",ui.page),"focus":ui.focus,
            "capture":format!("{:?}",c.game.capture()),"focused":c.focused,"action":action,
            "readback":frame.saved,"png":png,"near":frame.scene.current,"pending":frame.scene.pending,
            "columns":frame.scene.columns,"solid":frame.solid,"surface_ready":ui.surface_ready,
            "authority":sample.as_ref().map(|a|&a.record),"utility":utility
        });
        bind_pixels(&mut row, frame.saved, frame.rgba_sha256.as_deref())?;
        if let Some(request) = ui.request {
            c.dispatch_world(request, &NoPointer);
        }
        let closing = c.finish_ui(ui.output, ui.menu_drawn, None, &NoPointer);
        let f = c.game.frame();
        let after = c.ui.check_panel();
        let after_status = Status::read(&c.game)?;
        if driver.route.request() != 0 {
            row["after_status"] = after_status.record();
        }
        row["after_panel"] = json!(format!("{after:?}"));
        row["after_focus"] = json!(c.ui.menu.focused_label());
        row["after_flow"] = json!(format!("{:?}", f.flow));
        row["after_scope"] = json!(format!("{:?}", f.scope));
        row["after_generation"] = json!(f.generation);
        row["after_source"] = json!(f.frontier_source);
        row["after_editing"] = json!(c.ui.editing());
        row["after_consumes"] = json!(c.ui.consumes());
        row["after_capture"] = json!(format!("{:?}", c.game.capture()));
        row["after_local_running"] = json!(f.local_running);
        row["after_shutdown_pending"] = json!(f.shutdown_pending);
        if driver.route.stage == Stage::Stop && frame.flow == Flow::Home {
            row["manifest_bytes"] = json!(driver.guard.stopped(true)?);
            row["identity_same"] = json!(true);
            row["lock_released"] = json!(true);
        }
        self.log(row)?;
        let driver = self.utility.as_mut().unwrap();
        let next = driver
            .route
            .advance(Page {
                frame,
                layout: &ui.utility,
                drawing: &ui.drawing,
                surface_ready: ui.surface_ready,
                after,
                after_consumes: c.ui.consumes(),
                capture: c.game.capture(),
                sample,
                ticket: confirmation.map(|v| v.0),
                after_status,
            })
            .with_context(|| format!("供水供电验收步骤 {stage}"))?;
        ensure!(closing == (driver.route.stage == Stage::Done && driver.route.click.is_none()));
        if let Some(batch) = next {
            driver.batches += 1;
            ensure!(driver.batches <= 256);
            let mut event = if matches!(
                batch,
                Batch::Key(
                    exa_native_client::input::Key::PageUp | exa_native_client::input::Key::PageDown
                )
            ) {
                ensure!(
                    matches!(driver.route.stage, Stage::Details | Stage::Confirm)
                        && driver.route.ticket.is_some()
                );
                batch.send_details(c, &mut driver.keys, dpi)?
            } else {
                batch.send(c, &mut driver.keys, dpi)?
            };
            event["batch"] = json!(driver.batches);
            event["after_present"] = json!(count);
            event["panel"] = json!(format!("{:?}", c.ui.check_panel()));
            event["capture"] = json!(format!("{:?}", c.game.capture()));
            event["scope"] = json!(format!("{:?}", c.game.frame().scope));
            self.log(event)?;
        }
        Ok(closing)
    }
}
