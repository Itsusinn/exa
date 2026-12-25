//! Exercise production input under window-check without mutating game state.
mod authority;
pub(crate) mod checkpoint;
pub(in crate::check) mod fixture;
mod input;
mod layout;
pub(crate) mod operation;
mod route;
#[cfg(test)]
mod tests;

// Share fixed expectations with the CPU route so the live catalog cannot define its own test.
#[path = "../ui/world/tests/station/plan.rs"]
pub(crate) mod plan;
use super::industry::{Batch, Drawing};
use super::{menu::input::NoPointer, world::Guard, Check, Controls, Presented, Startup, Window};
use crate::{keys::Keys, ui::Overlay};
use anyhow::{ensure, Context, Result};
use exa_native_client::{input::Mode, Flow};
use exa_native_ui::Action;
pub(crate) use layout::{drawing, Layout, Upload};
use route::{Page, Route, Stage, SHOTS};
use serde_json::{json, Value};
use std::{fs::File, path::Path};
use winit::dpi::PhysicalSize;

const PROFILE: &str = "exa-native-station-v1";

pub(crate) fn active() -> bool {
    std::env::var_os("EXA_R10_NATIVE_STATION").is_some()
        || std::env::var_os("EXA_R10_NATIVE_OPERATION").is_some()
}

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
        let guard = Guard::open_station(path)?;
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
        self.bytes = budget(self.bytes, length)?;
        Ok(())
    }

    pub fn shot(&self) -> Option<&'static str> {
        self.route.shot
    }

    fn action(&mut self, c: &Controls, ui: &Overlay) -> Result<&'static str> {
        ensure!(c.mode == Mode::Virtual && (c.focused || self.route.stage == Stage::Focus));
        let f = c.game.frame();
        ensure!(!f.demo && !f.local_error && (!f.connected || f.local_running) && !c.ui.editing());
        self.guard.verify(true)?;
        let up = self.route.up;
        let expected = if matches!(up, Some("prepare" | "start")) {
            "Craft"
        } else {
            "None"
        };
        ensure!(ui.check_request() == if expected == "Craft" { "Other" } else { "None" });
        if expected == "Craft" {
            let id = format!("exa:{}", plan::JOBS[self.route.job - 1].0);
            let ticket = if up == Some("prepare") {
                let row = c
                    .game
                    .craft_catalog()
                    .ok()
                    .context("missing crafting catalog")?
                    .iter()
                    .find(|r| r.id == id)
                    .context("missing crafting recipe")?;
                if self.route.job == 5 {
                    let [target] = row.targets.as_slice() else {
                        anyhow::bail!("expected one dismantling target")
                    };
                    ensure!(target.item.slot == 13);
                    *target
                        .prepare
                        .as_ref()
                        .ok()
                        .context("dismantling unavailable")?
                } else {
                    row.prepare.context("crafting unavailable")?
                }
            } else {
                let s = c
                    .game
                    .craft_state()
                    .selection
                    .context("missing prepared recipe")?;
                ensure!(s.recipe_id == id && s.target_slot == (self.route.job == 5).then_some(13));
                s.start
            };
            ensure!(
                ui.check_craft() == Some(ticket),
                "craft ticket does not match the requested action"
            );
        }
        Ok(match (up, ui.output.action.as_ref()) {
            (Some("生存世界"), Some(Action::Start(actual))) => {
                let mut wanted = self.startup.clone();
                wanted.launch.mode = exa_native_client::settings::Mode::Survival;
                ensure!(
                    **actual == wanted
                        && f.flow == Flow::Home
                        && self.route.stage == Stage::Enter
                        && self.route.stops < 2
                );
                if self.route.stops == 0 {
                    self.guard.boundary(false)?;
                    self.guard.identity()?;
                } else {
                    self.guard.stopped(false)?;
                }
                "StartSurvival"
            }
            (Some("返回主菜单"), Some(Action::Disconnect))
                if f.flow == Flow::World && self.route.stage == Stage::Stop =>
            {
                "Disconnect"
            }
            (Some("退出游戏"), Some(Action::RequestExit))
                if f.flow == Flow::Home
                    && self.route.stage == Stage::Done
                    && self.route.stops == 2 =>
            {
                "RequestExit"
            }
            (Some("生存世界" | "返回主菜单" | "退出游戏"), _) => {
                anyhow::bail!("menu dispatch mismatch")
            }
            (_, None) => expected,
            _ => anyhow::bail!("unexpected action"),
        })
    }
    pub fn report(&mut self, c: &Controls, report: &mut Value) -> Result<()> {
        let f = c.game.frame();
        ensure!(self.route.stage == Stage::Done && self.route.stops == 2);
        ensure!(self.route.saved == SHOTS.len() && self.route.shot.is_none());
        ensure!(f.flow == Flow::Exited && !f.local_error && !f.connected && !f.world.ready);
        ensure!(!f.local_running && !f.shutdown_pending && f.frontier_source.is_none());
        let bytes = self.guard.stopped(false)?;
        ensure!(self.route.receipts == 15 && self.route.placements == 15);
        report["profile"] = json!(PROFILE);
        report["readbacks"] = json!(SHOTS);
        report["batches"] = json!(self.batches);
        report["stops"] = json!(self.route.stops);
        report["manifest_bytes"] = json!(bytes);
        report["identity_same"] = json!(true);
        report["placements"] = json!(self.route.placements);
        report["requests"] = json!(self.route.receipts);
        report["receipts"] = json!(self.route.receipts);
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
    pub fn station_failed(&mut self, c: &Controls, count: u64) {
        let Some(driver) = &self.station else { return };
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

    pub fn station_presented(
        &mut self,
        window: &Window,
        c: &mut Controls,
        frame: &Presented,
        ui: Overlay,
        count: u64,
    ) -> Result<bool> {
        let driver = self.station.as_mut().context("missing station driver")?;
        let action = driver.action(c, &ui)?;
        let dpi = window.scale_factor();
        let ppp = ui.output.full.pixels_per_point;
        ensure!(frame.size == [1280, 800] && window.inner_size() == PhysicalSize::new(1280, 800));
        ensure!(dpi == 1.25 && ppp == 1.25);

        let stage = driver.route.stage;
        let up = driver.route.up.take();
        let reopening = driver.route.stops == 1;
        let l = &ui.station;
        let hit = if up.is_some() {
            None
        } else {
            layout::label(stage, driver.route.job, &c.game)?.and_then(|name| l.find(&name))
        };
        let mut sample = Value::Null;
        if frame.flow == Flow::World {
            let entering = stage == Stage::Enter;
            let n = if reopening { 15 } else { 0 };
            if !entering || authority::ready(&c.game, n) && l.upload.faces.len() == n {
                if entering && frame.scene.ready(false) {
                    driver.guard.identity()?;
                }
                sample = driver
                    .route
                    .book
                    .read(&c.game, l, stage, reopening, frame.saved)?;
                if stage == Stage::Preview {
                    sample["preview"] =
                        authority::preview(driver.route.site - 1, &mut c.game, l, &ui.drawing)?;
                }
            }
        } else {
            ensure!(matches!(
                stage,
                Stage::Focus
                    | Stage::Single
                    | Stage::Survival
                    | Stage::Enter
                    | Stage::Stop
                    | Stage::Exit
                    | Stage::Done
            ));
        }
        let f = c.game.frame();
        ensure!(frame.flow == f.flow);
        if f.flow == Flow::Home {
            ensure!(ui.menu_drawn && frame.landscape_seconds.is_some() && frame.solid == 0);
            ensure!(!f.connected && !f.local_running && !f.shutdown_pending && !f.world.ready);
            ensure!(f.frontier_source.is_none() && f.world.log.is_empty() && !c.ui.editing());
            ensure!(ui.drawing.devices == 0 && ui.drawing.glyphs == 0);
            ensure!(c.game.design().is_none() && c.game.inspection().is_none());
        }

        let png = if frame.saved { driver.shot() } else { None };
        let mut drawing = ui.drawing.record();
        if !frame.saved && !driver.route.records_meters() {
            drawing.as_object_mut().unwrap().remove("rows");
        }
        let previous = c.game.craft_state().owner.map(|o| o.request_id);
        let mut row = json!({
            "present":count,"size":frame.size,"dpi":dpi,"ppp":ppp,"stage":format!("{stage:?}"),"job":driver.route.job,"site":driver.route.site,"stops":driver.route.stops,
            "flow":format!("{:?}",f.flow),"generation":f.generation,"source":f.frontier_source,
            "scope":format!("{:?}",f.scope),"ready":f.world.ready,"connected":f.connected,
            "local_running":f.local_running,"shutdown_pending":f.shutdown_pending,"local_error":f.local_error,
            "layout":l.record(hit.as_ref()),"page":format!("{:?}",ui.page),"focus":ui.focus,
            "capture":format!("{:?}",c.game.capture()),"focused":c.focused,"action":action,
            "readback":frame.saved,"png":png,"near":frame.scene.current,"pending":frame.scene.pending,
            "columns":frame.scene.columns,"solid":frame.solid,"surface_ready":ui.surface_ready,
            "authority":sample,"drawing":drawing
        });
        bind_pixels(&mut row, frame.saved, frame.rgba_sha256.as_deref())?;
        if let Some(request) = ui.request {
            c.dispatch_world(request, &NoPointer);
        }
        let closing = c.finish_ui(ui.output, ui.menu_drawn, None, &NoPointer);
        let f = c.game.frame();
        let after = c.ui.check_panel();

        let pending = c.game.craft_state().pending_id;
        row["after_pending"] = json!(pending);
        if up == Some("start") {
            let id = pending.context("craft request was not sent")?;
            ensure!(id > previous.context("missing craft sequence")? && id > driver.route.request);
            driver.route.request = id;
        } else if stage != Stage::Progress {
            ensure!(pending.is_none());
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
        let us = self.log_at_present(row)?;
        let driver = self.station.as_mut().unwrap();

        if up.is_some() {
            ensure!(closing == (stage == Stage::Done));
            return Ok(closing);
        }
        ensure!(!closing);
        let next = driver
            .route
            .advance(Page {
                us,
                c,
                f: frame,
                l,
                d: &ui.drawing,
                hit,
                surface: ui.surface_ready,
                sample: &sample,
            })
            .with_context(|| format!("station stage {stage:?}"))?;
        if let Some(batch) = next {
            driver.batches += 1;
            ensure!(driver.batches <= 2048);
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

fn budget(before: usize, len: usize) -> Result<usize> {
    ensure!(len < 32768);
    let n = before
        .checked_add(len + 1)
        .context("event length overflow")?;
    ensure!(n <= 128 * 1024 * 1024);
    Ok(n)
}
