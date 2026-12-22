//! Follow the distant terrain survey through the production sandbox, journal and camera.
mod route;
mod sample;

use super::{
    industry::{input::stroke, Batch, Layout},
    menu::input::NoPointer,
    world::Guard,
    Check, Controls, Presented, Startup, Window,
};
use crate::{keys::Keys, ui::Overlay};
use anyhow::{ensure, Context, Result};
use exa_native_client::{
    input::{Capture, Edge, Event, Key, Mode, Panel},
    Flow,
};
use exa_native_ui::Action;
use route::{Input, Route, Step, SHOTS};
pub(crate) use sample::Sample;
use serde_json::{json, Value};
use std::{fs::File, path::Path};

const PROFILE: &str = "exa-native-horizon-v3";

pub(super) struct Driver {
    pub startup: Startup,
    guard: Guard,
    keys: Keys,
    bytes: usize,
    batches: usize,
    pub shot: Option<&'static str>,
    route: Route,
}

impl Driver {
    pub fn open(out: &Path) -> Result<Self> {
        let guard = Guard::open_horizon(out)?;
        let startup = guard.startup()?;
        Ok(Self {
            startup,
            guard,
            keys: Keys::default(),
            bytes: 0,
            batches: 0,
            shot: None,
            route: Route::default(),
        })
    }

    pub fn account(&mut self, bytes: usize) -> Result<()> {
        ensure!(bytes <= 8192 && self.bytes + bytes < 64 * 1024 * 1024);
        self.bytes += bytes + 1;
        Ok(())
    }

    pub fn report(&mut self, c: &Controls, report: &mut Value) -> Result<()> {
        let f = c.game.frame();
        ensure!(self.route.step == Step::Done && self.route.stops == 2 && self.shot.is_none());
        ensure!(self.route.saved == SHOTS.len() && self.route.click.is_none());
        ensure!(!f.connected && !f.local_error && !f.world.ready && f.frontier_source.is_none());
        report["profile"] = json!(PROFILE);
        report["readbacks"] = json!(SHOTS);
        report["batches"] = json!(self.batches);
        report["stops"] = json!(self.route.stops);
        report["manifest_bytes"] = json!(self.guard.stopped(false)?);
        Ok(())
    }

    fn check_ui(&mut self, ui: &Overlay) -> Result<&'static str> {
        self.guard.verify(true)?;
        let released = self.route.released();
        let panel = ui.industry.panel;
        let expected = if self.route.step == Step::Dispatch {
            "Hud"
        } else {
            "None"
        };
        ensure!(ui.check_request() == expected);
        Ok(match (released, ui.output.action.as_ref()) {
            (Some("沙盒世界"), Some(Action::Start(start))) => {
                let mut expected = self.startup.clone();
                expected.launch.mode = exa_native_client::settings::Mode::Sandbox;
                ensure!(
                    **start == expected && panel == Panel::SinglePlayer && self.route.stops < 2
                );
                if self.route.stops == 0 {
                    self.guard.boundary(true)?;
                } else {
                    self.guard.stopped(false)?;
                }
                "Sandbox"
            }
            (Some("返回主菜单"), Some(Action::Disconnect)) if panel == Panel::Pause => {
                "Disconnect"
            }
            (Some("退出游戏"), Some(Action::RequestExit))
                if panel == Panel::Home && self.route.stops == 2 =>
            {
                "Exit"
            }
            (Some("单人游戏" | "视角") | None, None) => expected,
            _ => anyhow::bail!("Unexpected sandbox action"),
        })
    }

    fn send(&mut self, c: &mut Controls, dpi: f64, input: Input) -> Result<Value> {
        self.batches += 1;
        ensure!(self.batches <= 128 && c.mode == Mode::Virtual);
        match input {
            Input::Common(batch) => batch.send(c, &mut self.keys, dpi),
            Input::Chat(cmd) => {
                ensure!(
                    c.focused
                        && c.ui.check_panel() == Panel::Journal
                        && c.ui.editing()
                        && c.ui.consumes()
                );
                stroke(c, Key::Other(0), Some(cmd))?;
                Ok(json!({"virtual":"text","command":cmd}))
            }
            Input::West(edge) => {
                ensure!(c.focused && c.game.capture() == Capture::Captured && !c.ui.consumes());
                for key in [Key::A, Key::CtrlLeft] {
                    c.send(
                        Event::Key {
                            physical: key,
                            logical: key,
                            edge,
                            modifiers: Default::default(),
                        },
                        false,
                        &NoPointer,
                    );
                }
                Ok(json!({"virtual":"strafe","pressed":edge==Edge::Press}))
            }
        }
    }
}

impl Check {
    pub fn horizon_failed(&mut self, c: &Controls, count: u64) {
        let Some(driver) = &self.horizon else { return };
        if driver.guard.verify(true).is_err() {
            return;
        }
        let f = c.game.frame();
        let row = json!({"passed":false,"profile":PROFILE,"stage":format!("{:?}",driver.route.step),
            "controller":format!("{:?}",f.flow),"presented":count,"batches":driver.batches,
            "elapsed_ms":self.start.elapsed().as_millis(),"connected":f.connected,"local_running":f.local_running,
            "shutdown_pending":f.shutdown_pending,"local_error":f.local_error});
        let _ = self.log(row.clone());
        if let Ok(file) = File::create_new(self.out.join("result.json")) {
            let _ = serde_json::to_writer_pretty(file, &row);
        }
    }

    pub fn horizon_presented(
        &mut self,
        window: &Window,
        c: &mut Controls,
        frame: &Presented,
        ui: Overlay,
        count: u64,
    ) -> Result<bool> {
        let driver = self.horizon.as_mut().context("Missing horizon driver")?;
        let step = driver.route.step;
        let dpi = window.scale_factor();
        ensure!(
            frame.size == [1280, 800]
                && window.inner_size() == winit::dpi::PhysicalSize::new(1280, 800)
        );
        ensure!(c.mode == Mode::Virtual && (c.focused || step == Step::Focus));
        ensure!(frame.saved == driver.shot.is_some() && frame.saved == frame.rgba_sha256.is_some());
        let action = driver.check_ui(&ui)?;
        let f = c.game.frame();
        let w = f.world;
        let far = &w.distant;
        ensure!(f.flow == frame.flow && !f.local_error && !f.demo);
        ensure!(
            w.terrain.blocks.len() <= 392
                && far.raw_bytes() <= 48 << 20
                && far.tiles.len() <= 1536
                && far.desired.len() <= 1024
                && far.dirty.len() <= 1536
        );
        if f.flow == Flow::Home {
            ensure!(
                ui.menu_drawn
                    && frame.landscape_seconds.is_some()
                    && frame.solid == 0
                    && ui.horizon.empty()
            );
            ensure!(
                !f.connected
                    && !f.local_running
                    && !f.shutdown_pending
                    && !w.ready
                    && f.frontier_source.is_none()
            );
            ensure!(far.tiles.is_empty() && w.terrain.blocks.is_empty());
        }
        if f.flow == Flow::World {
            let online = w.online().context("Missing world")?;
            ensure!(f.connected && f.local_running && w.ready && !w.dead() && w.survival.is_none());
            ensure!(
                Some(online.source().connection) == f.frontier_source
                    && online.source().player_id == w.player_id
            );
        }
        let mut row = json!({"present":count,"stage":format!("{step:?}"),"size":frame.size,"dpi":dpi,
            "flow":format!("{:?}",f.flow),"generation":f.generation,"source":f.frontier_source,
            "connected":f.connected,"running":f.local_running,"shutdown":f.shutdown_pending,
            "ready":ui.surface_ready,"layout":ui.industry.record(),"action":action,
            "capture":format!("{:?}",c.game.capture()),"png":driver.shot,"rgba":frame.rgba_sha256,
            "near":frame.scene.current,"columns":frame.scene.columns,"pending":frame.scene.pending,
            "solid":frame.solid,"terrain":ui.horizon.record(f.generation,far.epoch)?,
            "epoch":far.epoch,"center":far.center,"raw":far.raw_bytes()});
        if let Some(camera) = c.game.camera() {
            row["view"] = json!({"feet":w.body.position,"position":w.authoritative_body().position,"flying":w.flying,"ground":w.authoritative_body().grounded,
                "eye":camera.eye,"yaw":camera.view.yaw,"pitch":camera.view.pitch,"fov":camera.fov_degrees,
                "ack":w.last_ack(),"tick":w.online().and_then(|s|s.tick())});
        }
        if let Some(request) = ui.request {
            c.dispatch_world(request, &NoPointer);
        }
        let closing = c.finish_ui(ui.output, ui.menu_drawn, None, &NoPointer);
        row["after_panel"] = json!(format!("{:?}", c.ui.check_panel()));
        row["after_flow"] = json!(format!("{:?}", c.game.frame().flow));
        if step == Step::Stop && frame.flow == Flow::Home {
            row["manifest_bytes"] = json!(driver.guard.stopped(true)?);
        }
        self.log(row)?;
        let driver = self.horizon.as_mut().unwrap();
        let ready = frame.scene.ready(false) && ui.surface_ready && frame.solid > 0;
        if step == Step::Enter && frame.flow == Flow::World && ready {
            driver.guard.identity()?;
        }
        let input = driver
            .route
            .advance(route::Page {
                c,
                frame,
                ready,
                layout: &ui.industry,
                sample: &ui.horizon,
            })
            .with_context(|| format!("Horizon stage {step:?}"))?;
        driver.shot = driver.route.reserved();
        ensure!(closing == (driver.route.step == Step::Done && driver.route.click.is_none()));
        if let Some(input) = input {
            let mut event = driver.send(c, dpi, input)?;
            event["batch"] = json!(driver.batches);
            event["after_present"] = json!(count);
            event["capture"] = json!(format!("{:?}", c.game.capture()));
            self.log(event)?;
        }
        Ok(closing)
    }
}
