//! Two isolated windows. Only the owner can pick up, after both readbacks finish.
pub(super) mod files;
pub(crate) mod ring;
pub(crate) mod rows;
mod work;

use super::*;
use crate::ground::GroundScene;
use exa_native_client::{settings::Mode as LaunchMode, Frame};
use files::Files;
use industry::input::{aimed, motion};
use serde_json::Value;

#[derive(Clone, Copy, Debug, PartialEq)]
enum Step {
    Login,
    Guard,
    Photo,
    Barrier,
    Removal,
    Drain,
    Restart,
    Done,
}

#[derive(Clone, Copy, Debug, PartialEq)]
enum View {
    Near,
    Overview,
    Rejoin,
}

pub(super) struct Driver {
    pub files: Files,
    pub bytes: usize,
    step: Step,
    view: View,
    taken: usize,
    previous: usize,
    source: Option<(u64, u64)>,
    tool: Option<[u8; 16]>,
    photos: Vec<&'static str>,
    presses: usize,
}

fn inventory(f: &Frame<'_>, owner: bool, taken: usize, rejoined: bool) -> Result<[u8; 16]> {
    let bag = &f.world.inventory;
    let credit = if owner { taken } else { 0 };
    ensure!(bag.slots.len() == 36 && bag.revision == if rejoined { 0 } else { credit as u64 });
    let tool = bag.slots[0]
        .as_ref()
        .and_then(|v| v.instance)
        .context("Missing tool")?;
    ensure!(tool.durability == 60 && tool.uuid != [0; 16]);
    for (i, item) in bag.slots.iter().enumerate() {
        let want = match i {
            0 => Some(("exa:crowbar", 1)),
            1 => Some(("exa:ration", 2)),
            2 => Some(("exa:drinking_water", 2)),
            3 if credit == 2 => Some(("exa:stone", 1)),
            8 => Some(("exa:bandage", if credit > 0 { 3 } else { 2 })),
            _ => None,
        };
        ensure!(
            item.as_ref().map(|v| (v.item_id.as_str(), v.quantity)) == want
                && (i == 0 || item.as_ref().is_none_or(|v| v.instance.is_none())),
            "Inventory slot {i} differs at removal {taken}"
        );
    }
    Ok(tool.uuid)
}

impl Driver {
    pub fn open(out: &Path) -> Result<Self> {
        Ok(Self {
            files: Files::open(out, files::Fixture::Drops)?,
            bytes: 0,
            step: Step::Login,
            view: View::Near,
            taken: 0,
            previous: 0,
            source: None,
            tool: None,
            photos: Vec::new(),
            presses: 0,
        })
    }

    fn limit(&self) -> usize {
        if self.files.total == 1026 {
            2
        } else {
            1
        }
    }

    fn name(&self) -> &'static str {
        match self.view {
            View::Near => ["before.png", "after.png", "inline.png"][self.taken],
            View::Overview => "overview.png",
            View::Rejoin => "rejoin.png",
        }
    }

    pub fn shot(&self) -> Option<&'static str> {
        (self.step == Step::Photo).then(|| self.name())
    }

    fn point(&self) -> [f32; 3] {
        match self.view {
            View::Near => [16.24, 7.46, 19.],
            _ if self.files.total == 1026 => [33., 8.5, 6.1],
            _ => [32., 8.5, 18.],
        }
    }

    fn aim(&mut self, c: &mut Controls, p: &SystemPointer<'_>) -> Result<Value> {
        let camera = c.game.camera().context("No camera")?;
        let target = self.point();
        let [dx, dy] = motion(camera, target, c.ui.file.values.sensitivity())?;
        c.send(Event::Motion { dx, dy }, false, p);
        ensure!(aimed(c.game.camera().context("Camera lost")?, target));
        self.step = if self.view == View::Rejoin {
            Step::Guard
        } else {
            Step::Photo
        };
        Ok(json!({"motion":[dx,dy],"target":target}))
    }

    fn inspect(&mut self, c: &Controls, g: &GroundScene) -> Result<()> {
        let f = c.game.frame();
        let fresh = self.view == View::Rejoin;
        let source = f.frontier_source.context("Missing connection")?;
        if let Some((generation, old)) = self.source {
            if fresh {
                ensure!(generation < f.generation && old != source);
            } else {
                ensure!((generation, old) == (f.generation, source));
            }
        } else {
            ensure!(!fresh);
            self.source = Some((f.generation, source));
        }
        rows::rows(&f, g, self.files.total, self.taken)?;
        let tool = inventory(&f, self.files.owner, self.taken, fresh)?;
        ensure!(*self.tool.get_or_insert(tool) == tool);
        let candidates = g
            .projection()
            .candidates(&f.render())
            .context("Missing pickup range")?;
        ensure!(
            candidates.len()
                == if self.files.owner {
                    self.limit() - self.taken
                } else {
                    0
                }
        );
        for (i, it) in candidates.iter().enumerate() {
            let (value, name) = rows::expected(self.files.total, self.taken + i);
            ensure!(it.instance == value && it.item_id == name);
        }
        Ok(())
    }

    fn advance(
        &mut self,
        c: &mut Controls,
        p: &SystemPointer<'_>,
        frame: &Presented,
        g: &GroundScene,
        materials: bool,
    ) -> Result<Value> {
        let f = c.game.frame();
        let w = f.world;
        let n = g.projection().len();
        ensure!(!f.local_running && !f.demo && !f.local_error);
        let ready = f.flow == Flow::World
            && f.connected
            && w.ready
            && w.body.grounded
            && w.terrain.blocks.len() == 392
            && w.online().is_some_and(|o| o.allows_input())
            && frame.scene.ready(false)
            && frame.solid > 0
            && materials;
        let left = self.files.total - self.taken;
        ensure!(
            w.ground_items().is_empty()
                || w.ground_items().len() == n
                || self.step == Step::Login && w.ground_items().len() == left
        );
        if !matches!(
            self.step,
            Step::Login | Step::Drain | Step::Restart | Step::Done
        ) {
            ensure!(
                ready && c.focused && c.game.capture() == Capture::Captured && !c.ui.consumes()
            );
            ensure!(n == left || self.step == Step::Removal && n + 1 == left);
        }
        match self.step {
            Step::Login => {
                ensure!(n == 0 || n == left);
                if ready {
                    self.inspect(c, g)?;
                    ensure!(c.game.capture() == Capture::Free);
                    c.focus(true, p);
                    click(c, p)?;
                    let mut input = self.aim(c, p)?;
                    input["focus_left"] = json!(true);
                    return Ok(input);
                }
            }
            Step::Guard => {
                ensure!(aimed(
                    c.game.camera().context("Missing view")?,
                    self.point()
                ));
                if g.ring.complete() {
                    self.step = Step::Photo;
                }
            }
            Step::Photo => {
                ensure!(self.view != View::Rejoin || g.ring.complete());
                ensure!(frame.saved && frame.rgba_sha256.is_some());
                ensure!(aimed(
                    c.game.camera().context("Missing view")?,
                    self.point()
                ));
                self.inspect(c, g)?;
                let name = self.name();
                self.photos.push(name);
                self.files.marker(&format!("{name}.ready"))?;
                // The owner may see this marker before the observer's next presentation.
                self.step = if !self.files.owner && self.taken < self.limit() {
                    Step::Removal
                } else {
                    Step::Barrier
                };
            }
            Step::Barrier if self.files.peer(&format!("{}.ready", self.name()))? => {
                if self.taken < self.limit() {
                    self.step = Step::Removal;
                    if self.files.owner {
                        for edge in [Edge::Press, Edge::Release] {
                            c.translated(
                                Event::Key {
                                    physical: Key::G,
                                    logical: Key::G,
                                    edge,
                                    modifiers: Default::default(),
                                },
                                false,
                                false,
                                p,
                            );
                        }
                        self.presses += 1;
                        return Ok(json!({"key":"G","press_release":true}));
                    }
                } else if self.view == View::Near {
                    self.view = View::Overview;
                    return self.aim(c, p);
                } else if self.view == View::Overview {
                    let effects = c.game.disconnect();
                    c.apply(effects, p);
                    self.step = Step::Drain;
                    return Ok(json!({"disconnect":true}));
                } else {
                    self.step = Step::Done;
                    return Ok(json!({"exit":true}));
                }
            }
            Step::Removal if n + 1 == left => {
                self.taken += 1;
                self.inspect(c, g)?;
                self.step = Step::Photo;
            }
            Step::Drain if f.flow == Flow::Home && !f.shutdown_pending => {
                ensure!(
                    n == 0
                        && !f.connected
                        && f.frontier_source.is_none()
                        && w.ground_items().is_empty()
                );
                self.files.marker("offline")?;
                self.step = Step::Restart;
            }
            Step::Restart => {
                ensure!(
                    f.flow == Flow::Home
                        && n == 0
                        && !f.connected
                        && c.game.capture() == Capture::Free
                );
                if self.files.peer("offline")? {
                    let effects = c.game.start(&self.files.startup, LaunchMode::Multiplayer)?;
                    c.apply(effects, p);
                    self.view = View::Rejoin;
                    self.step = Step::Login;
                    return Ok(json!({"reconnect":true}));
                }
            }
            _ => {}
        }
        Ok(Value::Null)
    }

    pub fn report(&self, v: &mut Value) -> Result<()> {
        ensure!(
            self.step == Step::Done
                && self.taken == self.limit()
                && self.photos.len() == self.limit() + 3
        );
        ensure!(self.presses == if self.files.owner { self.limit() } else { 0 });
        v["profile"] = json!("exa-native-drops-v2");
        v["owner"] = json!(self.files.owner);
        v["count"] = json!(self.files.total);
        v["picks"] = json!(self.presses);
        v["readbacks"] = json!(self.photos);
        Ok(())
    }
}

impl Check {
    pub fn is_drops(&self) -> bool {
        self.drops.is_some()
    }
    pub fn drops_presented(
        &mut self,
        window: &Window,
        c: &mut Controls,
        frame: &Presented,
        count: u64,
        g: &GroundScene,
        materials: bool,
    ) -> Result<bool> {
        let driver = self.drops.as_mut().context("Missing ground route")?;
        ensure!(
            c.mode == Mode::Virtual
                && frame.size == [1280, 800]
                && window.inner_size() == PhysicalSize::new(1280, 800)
        );
        ensure!(
            frame.saved == driver.shot().is_some() && frame.saved == frame.rgba_sha256.is_some()
        );
        let f = c.game.frame();
        let w = f.world;
        let stats = work::read(g, driver.previous)?;
        driver.previous = g.projection().len();
        let mut row = json!({"present":count,"stage":format!("{:?}",driver.step),"view":format!("{:?}",driver.view),
            "size":frame.size,"flow":format!("{:?}",f.flow),"connected":f.connected,"generation":f.generation,"source":f.frontier_source,
            "player":w.player_id,"tick":w.online().and_then(|s|s.ground_state()).map(|s|s.tick),"inventory":w.inventory.revision,
            "position":w.body.position,"camera":c.game.camera().map(|v|(v.eye,v.view.yaw,v.view.pitch)),
            "capture":format!("{:?}",c.game.capture()),"near":frame.scene.current,"pending":frame.scene.pending,
            "columns":frame.scene.columns,"solid":frame.solid,"materials":materials,"ground":stats,"ring":g.ring.event(),
            "png":driver.shot(),"rgba_sha256":frame.rgba_sha256});
        row["action"] = driver
            .advance(c, &SystemPointer(window), frame, g, materials)
            .with_context(|| format!("Ground route {:?} at presentation {count}", driver.step))?;
        let done = driver.step == Step::Done;
        self.log(row)?;
        if done {
            self.stage = Stage::Exit;
        }
        Ok(done)
    }
}
