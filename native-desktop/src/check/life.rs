//! Follow a new survival profile through death and a second login with virtual input.
mod route;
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
pub(super) use route::Click;
use route::{Input, Route, Step, SHOTS};
use serde_json::{json, Value};
use std::{fs::File, path::Path};

const PROFILE: &str = "exa-native-life-v1";

pub(super) struct Driver {
    pub startup: Startup,
    guard: Guard,
    keys: Keys,
    route: Route,
    bytes: usize,
    batches: usize,
    pub shot: Option<&'static str>,
}

impl Driver {
    pub fn open(path: &Path) -> Result<Self> {
        let guard = Guard::open_life(path)?;
        Ok(Self {
            startup: guard.startup()?,
            guard,
            keys: Keys::default(),
            route: Route::default(),
            bytes: 0,
            batches: 0,
            shot: None,
        })
    }
    pub fn account(&mut self, bytes: usize) -> Result<()> {
        ensure!(bytes <= 8192 && self.bytes + bytes < 64 * 1024 * 1024);
        self.bytes += bytes + 1;
        Ok(())
    }
    pub fn report(&mut self, c: &Controls, report: &mut Value) -> Result<()> {
        let f = c.game.frame();
        ensure!(
            self.route.step == Step::Done
                && self.route.stops == 2
                && self.route.saved == SHOTS.len()
                && self.shot.is_none()
        );
        ensure!(!f.connected && !f.local_error && !f.world.ready && f.frontier_source.is_none());
        report["profile"] = json!(PROFILE);
        report["readbacks"] = json!(SHOTS);
        report["stops"] = json!(self.route.stops);
        report["batches"] = json!(self.batches);
        report["manifest_bytes"] = json!(self.guard.stopped(false)?);
        Ok(())
    }

    fn action(&mut self, ui: &Overlay) -> Result<&'static str> {
        self.guard.verify(true)?;
        let target = self.route.released();
        let panel = ui.industry.panel;
        Ok(
            match (target, panel, ui.output.action.as_ref(), ui.check_request()) {
                (Some("survival"), Panel::SinglePlayer, Some(Action::Start(actual)), "None") => {
                    let mut expected = self.startup.clone();
                    expected.launch.mode = exa_native_client::settings::Mode::Survival;
                    ensure!(**actual == expected);
                    if self.route.stops == 0 {
                        self.guard.boundary(true)?;
                    } else {
                        self.guard.stopped(false)?;
                    }
                    "Survival"
                }
                (Some("home"), Panel::None, None, "Hud") if self.route.stops == 0 => "LeaveDead",
                (Some("successor"), Panel::None, None, "Hud") if self.route.stops == 1 => {
                    "Successor"
                }
                (Some("home"), Panel::Pause, Some(Action::Disconnect), "None")
                    if self.route.stops == 1 =>
                {
                    "Disconnect"
                }
                (Some("quit"), Panel::Home, Some(Action::RequestExit), "None")
                    if self.route.stops == 2 =>
                {
                    "Exit"
                }
                (None | Some("single" | "view"), _, None, "None") => "None",
                _ => anyhow::bail!("Unexpected survival UI action in {:?}", self.route.step),
            },
        )
    }

    fn send(&mut self, c: &mut Controls, dpi: f64, input: Input) -> Result<Value> {
        self.batches += 1;
        ensure!(self.batches <= 2048 && c.mode == Mode::Virtual);
        let send = |c: &mut Controls, key, edge| {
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
        };
        match input {
            Input::Common(b) => b.send(c, &mut self.keys, dpi),
            Input::Draft => {
                ensure!(c.ui.check_panel() == Panel::Journal && c.ui.editing() && c.ui.consumes());
                stroke(c, Key::Other(0), Some("unsent"))?;
                Ok(json!({"virtual":"draft","text":"unsent"}))
            }
            Input::Travel {
                point,
                walk,
                attack,
            } => {
                ensure!(
                    c.focused
                        && c.game.capture() == Capture::Captured
                        && c.ui.check_panel() == Panel::None
                        && !c.ui.consumes()
                );
                let aim = point
                    .map(|p| Batch::Aim(p).send(c, &mut self.keys, dpi))
                    .transpose()?;
                if let Some(pressed) = walk {
                    for k in [Key::W, Key::Space] {
                        send(c, k, if pressed { Edge::Press } else { Edge::Release });
                    }
                }
                if attack {
                    send(c, Key::F, Edge::Press);
                    send(c, Key::F, Edge::Release);
                }
                Ok(json!({"virtual":"travel","aim":aim,"walk_jump":walk,"attack":attack}))
            }
            Input::Collect => {
                ensure!(c.focused && c.game.capture() == Capture::Captured && !c.ui.consumes());
                send(c, Key::G, Edge::Press);
                send(c, Key::G, Edge::Release);
                Ok(json!({"virtual":"collect"}))
            }
        }
    }
}

impl Check {
    pub fn life_failed(&mut self, c: &Controls, count: u64) {
        let Some(driver) = &self.life else { return };
        if driver.guard.verify(true).is_err() {
            return;
        }
        let f = c.game.frame();
        let row = json!({"passed":false,"profile":PROFILE,"stage":format!("{:?}",driver.route.step),
        "presented":count,"batches":driver.batches,"controller":format!("{:?}",f.flow),
        "connected":f.connected,"local_running":f.local_running,"shutdown_pending":f.shutdown_pending,"local_error":f.local_error});
        let _ = self.log(row.clone());
        if let Ok(file) = File::create_new(self.out.join("result.json")) {
            let _ = serde_json::to_writer_pretty(file, &row);
        }
    }

    pub fn life_presented(
        &mut self,
        window: &Window,
        c: &mut Controls,
        frame: &Presented,
        ui: Overlay,
        count: u64,
    ) -> Result<bool> {
        let d = self.life.as_mut().context("Missing survival driver")?;
        let step = d.route.step;
        let dpi = window.scale_factor();
        ensure!(
            frame.size == [1280, 800]
                && window.inner_size() == winit::dpi::PhysicalSize::new(1280, 800)
        );
        ensure!(c.mode == Mode::Virtual && (c.focused || step == Step::Focus));
        ensure!(frame.saved == d.shot.is_some() && frame.saved == frame.rgba_sha256.is_some());
        let action = d.action(&ui)?;
        let f = c.game.frame();
        ensure!(f.flow == frame.flow && !f.local_error && !f.demo);
        let draws = ui.draws.as_ref().context("Missing encoded world")?;
        let ready = frame.scene.ready(false) && ui.surface_ready && frame.solid > 0;
        if step == Step::Enter && ready {
            d.guard.identity()?;
        }
        let authority = d.route.observe(&f, ui.bags, draws.hand_calls)?;
        let mut row = json!({"present":count,"stage":format!("{step:?}"),"size":frame.size,"dpi":dpi,
            "flow":format!("{:?}",f.flow),"generation":f.generation,"source":f.frontier_source,
            "connected":f.connected,"running":f.local_running,"shutdown":f.shutdown_pending,
            "ready":ready,"layout":ui.industry.record(),"action":action,"authority":authority,
            "capture":format!("{:?}",c.game.capture()),"png":d.shot,"rgba":frame.rgba_sha256,
            "near":frame.scene.current,"columns":frame.scene.columns,"pending":frame.scene.pending,
            "solid":frame.solid,"hand":draws.hand_calls,"particles":draws.particles,"bags":ui.bags,"labels":ui.glyph_quads});
        if let Some(request) = ui.request {
            c.dispatch_world(request, &NoPointer);
        }
        let closing = c.finish_ui(ui.output, ui.menu_drawn, None, &NoPointer);
        row["after_panel"] = json!(format!("{:?}", c.ui.check_panel()));
        row["after_flow"] = json!(format!("{:?}", c.game.frame().flow));
        if step == Step::Stop && frame.flow == Flow::Home {
            row["manifest_bytes"] = json!(d.guard.stopped(true)?);
        }
        self.log(row)?;
        let d = self.life.as_mut().unwrap();
        let input = d
            .route
            .advance(c, &ui.industry, ready, frame.saved, draws.hand_calls)
            .with_context(|| format!("Survival stage {step:?}"))?;
        d.shot = d.route.reserved();
        ensure!(closing == (d.route.step == Step::Done && d.route.click.is_none()));
        if let Some(input) = input {
            let mut event = d.send(c, dpi, input)?;
            event["batch"] = json!(d.batches);
            event["after_present"] = json!(count);
            event["capture"] = json!(format!("{:?}", c.game.capture()));
            self.log(event)?;
        }
        Ok(closing)
    }
}
