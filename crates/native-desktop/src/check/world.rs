//! Single-player survival under window-check. Derive every action from the presented UI.
mod authority;
pub(super) mod guard;
mod input;
mod layout;
mod route;
#[cfg(test)]
mod tests;

use super::{menu, Check, Controls, Presented, Startup, Window};
use crate::{keys::Keys, ui::Overlay};
use anyhow::{ensure, Context, Result};
use authority::Sample;
use exa_native_client::{
    input::{Mode, Panel},
    Flow,
};
pub(super) use guard::Guard;
pub(crate) use layout::Layout;
use layout::Target;
use menu::input::NoPointer;
use route::{Page, Route, Stage, SHOTS};
use serde_json::{json, Value};
use std::{fs::File, path::Path};
use winit::dpi::PhysicalSize;

const PROFILE: &str = "exa-native-world-v1";

pub(super) struct Driver {
    guard: Guard,
    pub startup: Startup,
    route: Route,
    keys: Keys,
    batches: u64,
    bytes: usize,
}

impl Driver {
    pub fn open(path: &Path) -> Result<Self> {
        let guard = Guard::open(path)?;
        Ok(Self {
            startup: guard.startup()?,
            guard,
            route: Route::default(),
            keys: Keys::default(),
            batches: 0,
            bytes: 0,
        })
    }

    pub fn account(&mut self, length: usize) -> Result<()> {
        self.bytes += length + 1;
        ensure!(
            length <= 8192 && self.bytes <= 64 * 1024 * 1024,
            "World check log exceeds limit"
        );
        Ok(())
    }

    pub fn shot(&self) -> Option<&'static str> {
        self.route.shot
    }

    fn check_action(&mut self, c: &Controls, ui: &Overlay) -> Result<&'static str> {
        let stage = self.route.stage;
        ensure!(c.mode == Mode::Virtual && (c.focused || stage == Stage::Focus));
        let f = c.game.frame();
        ensure!(!f.demo && !f.local_error && (!f.connected || f.local_running));
        self.guard.verify(true)?;
        ensure!(ui.request.is_none() || ui.hud_request && ui.world.matches(Panel::Journal));
        let action = self.route.action(
            &self.startup,
            ui.output.action.as_ref(),
            ui.request.is_some(),
        )?;
        match stage {
            Stage::Released(Target::Survival) => {
                ensure!(ui.page == Panel::SinglePlayer && f.flow == Flow::Home);
                if self.route.stops == 0 {
                    self.guard.boundary(true)?;
                } else {
                    self.guard.stopped(false)?;
                }
            }
            Stage::Released(Target::Home) => {
                ensure!(ui.page == Panel::Pause && f.flow == Flow::World);
            }
            Stage::Released(Target::Exit) => {
                ensure!(ui.page == Panel::Home && f.flow == Flow::Home);
            }
            _ => {}
        }
        Ok(action)
    }

    fn report(&mut self, c: &Controls, report: &mut Value) -> Result<()> {
        let f = c.game.frame();
        ensure!(self.route.stage == Stage::Done && self.route.stops == 2);
        ensure!(self.route.saved == SHOTS.len() && self.route.shot.is_none());
        ensure!(f.flow == Flow::Exited && !f.local_error && !f.connected && !f.world.ready);
        ensure!(!f.local_running && !f.shutdown_pending && f.frontier_source.is_none());
        let bytes = self.guard.stopped(false)?;
        report["profile"] = json!(PROFILE);
        report["readbacks"] = json!(SHOTS);
        report["batches"] = json!(self.batches);
        report["stops"] = json!(self.route.stops);
        report["manifest_bytes"] = json!(bytes);
        report["identity_same"] = json!(true);
        report["connected"] = json!(f.connected);
        report["local_running"] = json!(f.local_running);
        report["shutdown_pending"] = json!(f.shutdown_pending);
        report["local_error"] = json!(f.local_error);
        Ok(())
    }
}

impl Check {
    pub fn is_world(&self) -> bool {
        self.world.is_some()
            || self.life.is_some()
            || self.rescue.is_some()
            || self.horizon.is_some()
            || self.industry.is_some()
            || self.utility.is_some()
            || self.station.is_some()
            || self.operation.is_some()
    }

    pub fn world_report(&mut self, c: &Controls, report: &mut Value) -> Result<()> {
        if let Some(driver) = &mut self.world {
            driver.report(c, report)?;
        }
        Ok(())
    }

    /// After failure keep ticking until shutdown. Record only stage and cleanup without raw errors or identities.
    pub fn world_failed(&mut self, c: &Controls, count: u64) {
        if self.life.is_some() {
            return self.life_failed(c, count);
        }
        if self.horizon.is_some() {
            return self.horizon_failed(c, count);
        }
        if self.industry.is_some() {
            return self.industry_failed(c, count);
        }
        if self.utility.is_some() {
            return self.utility_failed(c, count);
        }
        if self.station.is_some() {
            return self.station_failed(c, count);
        }
        if self.operation.is_some() {
            return self.operation_failed(c, count);
        }
        let Some(driver) = &self.world else { return };
        if driver.guard.verify(true).is_err() {
            return;
        }
        let f = c.game.frame();
        let row = json!({"passed":false,"profile":PROFILE,"stage":format!("{:?}",driver.route.stage),
            "controller":format!("{:?}",f.flow),"presented":count,"batches":driver.batches,
            "elapsed_ms":self.start.elapsed().as_millis(),"connected":f.connected,
            "local_running":f.local_running,"shutdown_pending":f.shutdown_pending,"local_error":f.local_error});
        let _ = self.log(row.clone());
        if let Ok(file) = File::create_new(self.out.join("result.json")) {
            let _ = serde_json::to_writer_pretty(file, &row);
        }
    }

    pub fn world_presented(
        &mut self,
        window: &Window,
        c: &mut Controls,
        frame: &Presented,
        ui: Overlay,
        count: u64,
    ) -> Result<bool> {
        if self.rescue.is_some() {
            return self.rescue_presented(window, c, frame, ui, count);
        }
        if self.life.is_some() {
            return self.life_presented(window, c, frame, ui, count);
        }
        if self.horizon.is_some() {
            return self.horizon_presented(window, c, frame, ui, count);
        }
        if self.industry.is_some() {
            return self.industry_presented(window, c, frame, ui, count);
        }
        if self.utility.is_some() {
            return self.utility_presented(window, c, frame, ui, count);
        }
        if self.station.is_some() {
            return self.station_presented(window, c, frame, ui, count);
        }
        if self.operation.is_some() {
            return self.operation_presented(window, c, frame, ui, count);
        }
        let driver = self.world.as_mut().context("Missing world driver")?;
        let stage = driver.route.stage;
        let action = driver.check_action(c, &ui)?;
        let dpi = window.scale_factor();
        let ppp = ui.output.full.pixels_per_point;
        ensure!(frame.size == [1280, 800] && window.inner_size() == PhysicalSize::new(1280, 800));
        ensure!(dpi.is_finite() && dpi > 0. && ppp.is_finite() && ppp > 0.);
        let f = c.game.frame();
        ensure!(frame.flow == f.flow);
        if f.flow == Flow::Home {
            ensure!(ui.menu_drawn && frame.landscape_seconds.is_some() && frame.solid == 0);
            ensure!(!f.connected && !f.local_running && !f.shutdown_pending && !f.world.ready);
            ensure!(f.frontier_source.is_none() && f.world.log.is_empty() && !c.ui.editing());
        }
        let sample = (frame.flow == Flow::World)
            .then(|| Sample::read(&f))
            .transpose()?;
        if stage == Stage::Entering
            && sample.is_some()
            && driver.route.live.is_none()
            && frame.scene.ready(false)
        {
            driver.guard.identity()?;
        }
        let png = if frame.saved { driver.shot() } else { None };
        let mut row = json!({
            "present":count,"size":frame.size,"dpi":dpi,"ppp":ppp,"stage":format!("{stage:?}"),
            "flow":format!("{:?}",f.flow),"generation":f.generation,"source":f.frontier_source,
            "scope":format!("{:?}",f.scope),"ready":f.world.ready,"connected":f.connected,
            "local_running":f.local_running,"shutdown_pending":f.shutdown_pending,"local_error":f.local_error,
            "layout":ui.world.record(),"page":format!("{:?}",ui.page),"focus":ui.focus,
            "capture":format!("{:?}",c.game.capture()),"focused":c.focused,"action":action,
            "readback":frame.saved,"png":png,"near":frame.scene.current,"pending":frame.scene.pending,
            "columns":frame.scene.columns,"solid":frame.solid,"authority":sample.map(Sample::record)
        });
        if let Some(request) = ui.request {
            c.dispatch_world(request, &NoPointer);
        }
        let closing = c.finish_ui(ui.output, ui.menu_drawn, None, &NoPointer);
        let f = c.game.frame();
        let after = c.ui.check_panel();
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
        if stage == Stage::Stopping && frame.flow == Flow::Home {
            row["manifest_bytes"] = json!(driver.guard.stopped(true)?);
            row["identity_same"] = json!(true);
            row["lock_released"] = json!(true);
        }
        self.log(row)?;
        let driver = self.world.as_mut().unwrap();
        let next = driver
            .route
            .advance(Page {
                frame,
                layout: &ui.world,
                after,
                focus: c.ui.menu.focused_label(),
                capture: c.game.capture(),
                consumes: c.ui.consumes(),
                sample,
            })
            .with_context(|| format!("World check step {stage:?}"))?;
        ensure!(closing == (driver.route.stage == Stage::Done));
        if let Some(batch) = next {
            driver.batches += 1;
            ensure!(driver.batches <= 64);
            let mut event = batch.send(c, &mut driver.keys, dpi)?;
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
