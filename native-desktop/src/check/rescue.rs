//! Verify partial pickup and succession across two isolated window clients.
mod ledger;
use super::{
    drops::files::{Files, Fixture},
    industry::{Batch, Layout},
    life::Click,
    menu::input::NoPointer,
    Check, Controls, Presented,
};
use crate::{keys::Keys, ui::Overlay};
use anyhow::{ensure, Context, Result};
use exa_native_client::{
    input::{Capture, Edge, Event, Key, Mode, Panel},
    settings::Mode as LaunchMode,
    Flow,
};
use serde_json::{json, Value};
use std::path::Path;
use winit::{dpi::PhysicalSize, window::Window};

const PROFILE: &str = "exa-native-rescue-v1";
const OWNER: [&str; 4] = ["death.png", "rejoin.png", "inherit.png", "balance.png"];
const HELPER: [&str; 3] = ["public.png", "full.png", "empty.png"];

#[derive(Clone, Copy, Debug, PartialEq)]
enum Step {
    Focus,
    Join,
    Death,
    WaitHelper,
    Leave,
    Rejoin,
    Restored,
    Spawn,
    CaptureView,
    Watch,
    Bag,
    Partial,
    Cooldown,
    Rejected,
    Empty,
    Finish,
    Done,
}

enum Input {
    Common(Batch),
    Collect,
    Reconnect,
    Exit,
}

pub(super) struct Driver {
    pub files: Files,
    pub bytes: usize,
    pub shot: Option<&'static str>,
    keys: Keys,
    step: Step,
    click: Option<Click>,
    saved: usize,
    batches: usize,
    resume: u64,
    ledger: ledger::Ledger,
}

impl Driver {
    pub fn open(path: &Path) -> Result<Self> {
        Ok(Self {
            files: Files::open(path, Fixture::Rescue)?,
            bytes: 0,
            shot: None,
            keys: Keys::default(),
            step: Step::Focus,
            click: None,
            saved: 0,
            batches: 0,
            resume: 0,
            ledger: Default::default(),
        })
    }

    fn shots(&self) -> &'static [&'static str] {
        if self.files.owner {
            &OWNER
        } else {
            &HELPER
        }
    }

    pub fn report(&self, c: &Controls, v: &mut Value) -> Result<()> {
        let f = c.game.frame();
        ensure!(self.step == Step::Done && self.click.is_none() && self.shot.is_none());
        ensure!(
            self.saved == self.shots().len() && !f.connected && !f.local_error && !f.world.ready
        );
        v["profile"] = json!(PROFILE);
        v["owner"] = json!(self.files.owner);
        v["readbacks"] = json!(self.shots());
        v["batches"] = json!(self.batches);
        Ok(())
    }

    fn click(&mut self, l: &Layout, target: &'static str, next: Step) -> Result<Option<Input>> {
        let pixel = l.pixel(target)?;
        self.step = next;
        self.click = Some(Click::Hover(target, pixel));
        Ok(Some(Input::Common(Batch::Hover(target, pixel))))
    }

    fn photo(&mut self, name: &'static str) -> Result<bool> {
        ensure!(self.shots().get(self.saved) == Some(&name));
        if let Some(pending) = self.shot.take() {
            ensure!(pending == name);
            self.saved += 1;
            return Ok(true);
        }
        self.shot = Some(name);
        Ok(false)
    }

    fn advance(
        &mut self,
        c: &Controls,
        l: &Layout,
        ready: bool,
        hand: usize,
    ) -> Result<Option<Input>> {
        use Step::*;
        let f = c.game.frame();
        let w = f.world;
        let owner = self.files.owner;
        let captured = c.game.capture() == Capture::Captured;
        if let Some(click) = self.click.take() {
            ensure!(self.shot.is_none());
            return Ok(click
                .advance(&mut self.click, l, captured)?
                .map(Input::Common));
        }
        if !matches!(self.step, Focus | Join | Leave | Rejoin | Done) {
            ensure!(ready && f.flow == Flow::World && f.connected);
        }
        let bag = w.survival.as_ref().and_then(|s| s.remains.first());
        let tick = || {
            w.online()
                .and_then(|o| o.tick())
                .context("Missing world tick")
        };
        match self.step {
            Focus => {
                self.step = Join;
                return Ok(Some(Input::Common(Batch::Focus)));
            }
            Join | Rejoin => {
                ensure!(matches!(f.flow, Flow::Entering | Flow::World) && !captured);
                if !ready || f.flow != Flow::World {
                    return Ok(None);
                }
                if owner {
                    if w.dead() {
                        self.step = if self.step == Join { Death } else { Restored };
                    } else {
                        ensure!(self.step == Join);
                    }
                } else if w.last_ack() > 0 {
                    self.step = CaptureView;
                }
            }
            Death | Restored => {
                ensure!(owner && w.dead() && !captured && hand == 0 && !l.editing && !l.has("hp"));
                ensure!(["cold", "location", "public", "successor", "home"]
                    .into_iter()
                    .all(|s| l.has(s)));
                if self.step == Death {
                    if self.photo("death.png")? {
                        self.files.marker("dead")?;
                        self.step = WaitHelper;
                    }
                } else if self.photo("rejoin.png")? {
                    return self.click(l, "successor", Spawn);
                }
            }
            WaitHelper => {
                ensure!(w.dead() && !captured && l.has("cold"));
                if self.files.peer("partial")? {
                    return self.click(l, "home", Leave);
                }
            }
            Leave => {
                ensure!(matches!(f.flow, Flow::Stopping | Flow::Home));
                if f.flow == Flow::Home && !f.shutdown_pending {
                    ensure!(!f.connected && f.frontier_source.is_none() && !w.ready && !captured);
                    self.step = Rejoin;
                    return Ok(Some(Input::Reconnect));
                }
            }
            Spawn => {
                ensure!(!captured);
                if !w.dead() {
                    self.step = CaptureView;
                }
            }
            CaptureView => {
                ensure!(!w.dead() && !captured);
                if !l.consumes && l.has("free") {
                    return self.click(l, "view", Watch);
                }
            }
            Watch => {
                ensure!(captured && !w.dead());
                if let Some(b) = bag {
                    if !owner && !self.files.peer("dead")? {
                        return Ok(None);
                    }
                    ensure!(b.reachable && l.has("relic") && hand > 0);
                    let [x, y, z] = b.position;
                    self.step = Bag;
                    return Ok(Some(Input::Common(Batch::Aim([x, y + 0.25, z]))));
                }
            }
            Bag => {
                ensure!(captured && l.has("relic") && hand > 0 && l.has("hp"));
                ensure!(l.has("second") == owner && bag.is_some_and(|b| b.reachable));
                if self.photo(if owner { "inherit.png" } else { "public.png" })? {
                    self.step = if owner { Empty } else { Partial };
                    return Ok(Some(Input::Collect));
                }
            }
            Partial => {
                ensure!(bag.is_some() && w.container_error.is_empty());
                if w.inventory.revision == 1 {
                    self.resume = tick()? + 15;
                    self.step = Cooldown;
                }
            }
            Cooldown => {
                ensure!(bag.is_some() && w.inventory.revision == 1 && w.container_error.is_empty());
                if tick()? >= self.resume {
                    self.step = Rejected;
                    return Ok(Some(Input::Collect));
                }
            }
            Rejected => {
                ensure!(w.inventory.revision == 1 && bag.is_some());
                if !w.container_error.is_empty() {
                    ensure!(
                        w.container_error.contains("背包已满") && l.has("full"),
                        "Expected the inventory full warning"
                    );
                    if self.photo("full.png")? {
                        self.files.marker("partial")?;
                        self.step = Empty;
                    }
                }
            }
            Empty => {
                ensure!(captured && hand > 0);
                if bag.is_none() {
                    ensure!(w.inventory.revision == 1 && !l.has("relic"));
                    if self.photo(if owner { "balance.png" } else { "empty.png" })? {
                        self.files.marker("clear")?;
                        self.step = Finish;
                    }
                }
            }
            Finish => {
                ensure!(bag.is_none() && w.inventory.revision == 1 && !l.has("relic"));
                if self.files.peer("clear")? {
                    self.step = Done;
                    return Ok(Some(Input::Exit));
                }
            }
            Done => {
                ensure!(f.flow == Flow::Stopping && !f.connected && f.frontier_source.is_none());
                ensure!(!captured && !w.ready && hand == 0 && self.shot.is_none());
            }
        }
        Ok(None)
    }

    fn send(&mut self, c: &mut Controls, dpi: f64, input: Input) -> Result<Value> {
        self.batches += 1;
        ensure!(self.batches <= 32 && c.mode == Mode::Virtual);
        match input {
            Input::Common(batch) => batch.send(c, &mut self.keys, dpi),
            Input::Reconnect => {
                let effects = c.game.start(&self.files.startup, LaunchMode::Multiplayer)?;
                c.apply(effects, &NoPointer);
                Ok(json!({"virtual":"reconnect"}))
            }
            Input::Collect => {
                ensure!(c.focused && c.game.capture() == Capture::Captured && !c.ui.consumes());
                for edge in [Edge::Press, Edge::Release] {
                    c.send(
                        Event::Key {
                            physical: Key::G,
                            logical: Key::G,
                            edge,
                            modifiers: Default::default(),
                        },
                        false,
                        &NoPointer,
                    );
                }
                Ok(json!({"virtual":"collect","edges":["down","up"]}))
            }
            Input::Exit => {
                c.ui.sound.silence();
                let effects = c.game.request_exit();
                c.apply(effects, &NoPointer);
                Ok(json!({"virtual":"exit"}))
            }
        }
    }
}

impl Check {
    pub fn rescue_presented(
        &mut self,
        window: &Window,
        c: &mut Controls,
        frame: &Presented,
        ui: Overlay,
        count: u64,
    ) -> Result<bool> {
        let d = self.rescue.as_mut().context("Missing rescue driver")?;
        let step = d.step;
        let dpi = window.scale_factor();
        ensure!(frame.size == [1280, 800] && window.inner_size() == PhysicalSize::new(1280, 800));
        ensure!(c.mode == Mode::Virtual && (c.focused || step == Step::Focus));
        ensure!(frame.saved == d.shot.is_some() && frame.saved == frame.rgba_sha256.is_some());
        let f = c.game.frame();
        ensure!(f.flow == frame.flow && !f.local_error && !f.local_running && !f.demo);
        let draws = ui.draws.as_ref().context("Missing encoded world")?;
        ensure!(step != Step::Done || ui.bags == 0 && !frame.saved);
        let ready = frame.scene.ready(false) && ui.surface_ready && frame.solid > 0;
        let action = match (&d.click, ui.industry.panel, ui.check_request()) {
            (Some(Click::Up("home")), Panel::None, "Hud") if f.world.dead() => "LeaveDead",
            (Some(Click::Up("successor")), Panel::None, "Hud") if f.world.dead() => "Successor",
            (
                Some(Click::Up("view")) | None | Some(Click::Down(..) | Click::Hover(..)),
                _,
                "None",
            ) => "None",
            _ => anyhow::bail!("Unexpected action during {step:?}"),
        };
        ensure!(ui.output.action.is_none());
        let authority = d
            .ledger
            .observe(&f, d.files.owner, step, ui.bags, draws.hand_calls)
            .with_context(|| format!("Rescue ledger at {count} in {step:?}"))?;
        let mut row = json!({"present":count,"stage":format!("{step:?}"),"size":frame.size,"dpi":dpi,
            "flow":format!("{:?}",f.flow),"generation":f.generation,"source":f.frontier_source,
            "connected":f.connected,"ready":ready,"layout":ui.industry.record(),"action":action,"authority":authority,
            "capture":format!("{:?}",c.game.capture()),"png":d.shot,"rgba":frame.rgba_sha256,
            "near":frame.scene.current,"columns":frame.scene.columns,"pending":frame.scene.pending,
            "solid":frame.solid,"hand":draws.hand_calls,"bags":ui.bags});
        if let Some(request) = ui.request {
            c.dispatch_world(request, &NoPointer);
        }
        ensure!(!c.finish_ui(ui.output, ui.menu_drawn, None, &NoPointer));
        row["after_flow"] = json!(format!("{:?}", c.game.frame().flow));
        let input = d
            .advance(c, &ui.industry, ready, draws.hand_calls)
            .with_context(|| format!("Rescue stage {step:?} at {count}"))?;
        let closing = d.step == Step::Done;
        if let Some(input) = input {
            let mut event = d.send(c, dpi, input)?;
            event["batch"] = json!(d.batches);
            event["capture"] = json!(format!("{:?}", c.game.capture()));
            row["input"] = event;
        }
        self.log(row)?;
        Ok(closing)
    }
}
