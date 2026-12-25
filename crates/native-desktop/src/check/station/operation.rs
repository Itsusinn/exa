//! Drive the stopped station through normal menu, world and inspection inputs.
mod action;
mod observe;
#[cfg(test)]
pub(crate) mod online;
pub(crate) mod record;
mod steps;
mod window;
pub(in crate::check) use window::Driver;

use super::{
    authority, input::Input, layout::Hit, Batch, Controls, Keys, Layout, NoPointer, Startup,
};
use anyhow::{ensure, Context, Result};
use exa_native_client::{
    input::{Capture as Cursor, Edge, Event, Key, Mode, Panel},
    inspection::{Change, Feedback},
    inventory::Gather,
    utility::UtilityStatus,
    Controller, Flow,
};
use exa_native_ui::Action;
use record::{seconds, Balance, Book, NEEDS};
use serde_json::{json, Value};
use steps::{
    Step::{self, *},
    ROUTE, SHOTS,
};

struct Page<'a> {
    c: &'a Controls,
    layout: &'a Layout,
    ready: bool,
    saved: bool,
    us: u128,
}

struct Route {
    index: usize,
    book: Book,
    scheduled: Option<&'static str>,
    captures: usize,
    stops: usize,
    click: action::Click,
    sent: bool,
    walking: bool,
    until: Option<u64>,
    old: u64,
    requests: u64,
    needs: u64,
    pending_item: Option<exa_native_client::inventory::Action>,
    item_frames: u8,
    start: Option<Balance>,
    frozen: Option<Value>,
    before: Option<Value>,
    source: Option<(u64, u64)>,
    position: [f32; 3],
}

enum Send {
    Batch(Batch),
    Walk([f32; 2], Option<Edge>),
    Page(Key),
    Need(Key),
    Remove,
}

impl Route {
    fn new(book: Book) -> Self {
        Self {
            index: 0,
            book,
            scheduled: None,
            captures: 0,
            stops: 0,
            click: Default::default(),
            sent: false,
            walking: false,
            until: None,
            old: 0,
            requests: 0,
            needs: 0,
            pending_item: None,
            item_frames: 0,
            start: None,
            frozen: None,
            before: None,
            source: None,
            position: [0.; 3],
        }
    }

    fn step(&self) -> Result<Step> {
        ROUTE
            .get(self.index)
            .copied()
            .context("Unexpected frame after exit")
    }

    fn next(&mut self) {
        self.index += 1;
        self.click = Default::default();
        self.until = None;
        self.sent = false;
    }

    fn once(&mut self, b: Batch) -> Option<Send> {
        self.sent = true;
        Some(Send::Batch(b))
    }

    fn advance(&mut self, p: Page<'_>) -> Result<Option<Send>> {
        let step = self.step()?;
        let g = &p.c.game;
        let f = g.frame();
        let w = f.world;
        let panel = p.layout.panel;
        ensure!(!f.local_error && !f.demo && !w.dead());
        ensure!(p.saved == self.scheduled.is_some() && (!p.saved || p.ready));
        let active = matches!(
            step,
            Walk(_)
                | Select(_)
                | Aim(_)
                | Need(..)
                | DrinkTarget
                | Rewire
                | Remove(_)
                | Connect
                | Pause
        );
        if active {
            ensure!(g.capture() == Cursor::Captured && panel == Panel::None);
            if let Need(_, id) = step {
                if self.item_frames != 0 {
                    ensure!(self.sent && self.pending_item.is_none());
                    ensure!(p.layout.consumes && p.c.ui.consumes() == (self.item_frames == 2));
                    let n = &w.survival.as_ref().context("Missing needs")?.needs;
                    ensure!(n.request_id == id - 1 || n.request_id == id);
                    self.item_frames -= 1;
                    return Ok(None);
                }
            }
            ensure!(!p.layout.consumes);
        }
        if !matches!(step, Focus | Single | Survival | Enter | Home | Stop | Exit) {
            ensure!(
                f.connected && f.local_running && f.flow == Flow::World && w.ready && w.hp == 100
            );
        }
        match step {
            Focus => {
                ensure!(panel == Panel::Home);
                self.next();
                return Ok(Some(Send::Batch(Batch::Focus)));
            }
            Enter => {
                ensure!(matches!(f.flow, Flow::Entering | Flow::World));
                if !p.ready || !authority::ready(g, 15) {
                    return Ok(None);
                }
                ensure!(
                    panel == Panel::None
                        && g.capture() == Cursor::Free
                        && g.utility_status() == &UtilityStatus::Idle
                );
                let ident = (
                    f.generation,
                    f.frontier_source.context("Missing connection")?,
                );
                if let Some((gen, src)) = self.source {
                    ensure!(gen != ident.0 && src != ident.1 && self.stops == 1);
                } else {
                    ensure!(self.stops == 0);
                }
                self.source = Some(ident);
            }
            Single | Survival | Capture | Home | Exit | Adjust(_) | Control(..) | Submit(..)
            | Verify(_) => return self.interact(step, &p),
            Close => {
                if !self.sent {
                    ensure!(panel == Panel::Inspection && g.capture() == Cursor::Free);
                    return Ok(self.once(Batch::Key(Key::Escape)));
                }
                ensure!(p.c.ui.check_panel() == Panel::None && g.inspection().is_none());
                if panel != Panel::None || p.c.ui.consumes() || p.layout.consumes {
                    return Ok(None);
                }
            }
            Walk(goal) => return self.walk(&p, goal),
            Select(slot) => {
                if !self.sent {
                    return Ok(self.once(Batch::Key(Key::Digit(slot + 1))));
                }
                if w.inventory.selected != slot || !p.ready {
                    return Ok(None);
                }
            }
            Aim(id) => {
                let d = w.terrain.equipment.get(&id).context("Missing aim target")?;
                if !self.sent {
                    let [x, y, z] = d.origin;
                    let h = if matches!(id, 6 | 8) { 0.65 } else { 0.5 };
                    return Ok(self.once(Batch::Aim([
                        x as f32 + 0.5,
                        y as f32 + h,
                        z as f32 + 0.5,
                    ])));
                }
                ensure!(target(g) == Some(id), "Missed device #{id}");
            }
            Inspect(id) => {
                ensure!(target(g) == Some(id));
                if !self.sent {
                    return Ok(self.once(Batch::Key(Key::E)));
                }
                ensure!(
                    g.inspection_target().is_some_and(|t| t.id == id)
                        && g.capture() == Cursor::Free
                );
                if panel != Panel::Inspection || !p.layout.has("设备检查") {
                    return Ok(None);
                }
            }
            Remove(id) => {
                if !self.sent {
                    ensure!(target(g) == Some(id) && matches!(id, 12 | 15));
                    if id == 12 {
                        ensure!(pumping(g) && Balance::read(g)?.stock < 64);
                    } else {
                        let gen = &w.terrain.equipment[&15];
                        ensure!(!gen.enabled && !gen.is_empty() && w.container_error.is_empty());
                        self.frozen = Some(facts(g));
                    }
                    self.old = w.equipment_geometry_revision;
                    self.sent = true;
                    return Ok(Some(Send::Remove));
                }
                if id == 12 {
                    if w.terrain.equipment.contains_key(&12) || !stopped(g) || !p.ready {
                        return Ok(None);
                    }
                    ensure!(
                        w.equipment_geometry_revision > self.old
                            && w.terrain.equipment.len() == 14
                            && w.inventory.revision == 3
                    );
                } else {
                    ensure!(self.frozen.as_ref() == Some(&facts(g)) && w.inventory.revision == 4);
                    if !w.container_error.contains("仍有物料，不能拆除") {
                        return Ok(None);
                    }
                }
            }
            Rewire => {
                if !self.sent {
                    return Ok(self.once(Batch::Aim([30.5, 48., 38.5])));
                }
                preview(g, p.layout)?;
            }
            Connect => {
                if !self.sent {
                    preview(g, p.layout)?;
                    self.old = w.equipment_geometry_revision;
                    return Ok(self.once(Batch::Place));
                }
                if !p.ready || !w.terrain.equipment.contains_key(&16) {
                    return Ok(None);
                }
                ensure!(
                    w.equipment_geometry_revision > self.old
                        && w.inventory.revision == 4
                        && !w.terrain.equipment.contains_key(&12)
                        && w.terrain.equipment[&16].origin == [30, 48, 38]
                );
            }
            Need(key, id) => {
                let n = &w
                    .survival
                    .as_ref()
                    .context("Missing survival snapshot")?
                    .needs;
                if !self.sent {
                    ensure!(self.needs + 1 == id && n.request_id + 1 == id && n.claim_in == 0);
                    if key == Key::U && n.water >= 9990 {
                        return Ok(None);
                    }
                    if key == Key::H {
                        ensure!(drink_target(g));
                    }
                    let items = g.inventory().context("Missing inventory")?;
                    let ticket = match key {
                        Key::U if w.inventory.selected == 0 => items.use_stack(0),
                        Key::H => items.gather(),
                        Key::K => items.claim(),
                        _ => None,
                    }
                    .context("Missing survival action")?;
                    ensure!(self.pending_item.replace(ticket).is_none());
                    // The queued shortcut consumes its dispatch layout and blocks input until the next layout.
                    self.item_frames = 2;
                    self.old = n.water.into();
                    self.sent = true;
                    return Ok(Some(Send::Need(key)));
                }
                if n.request_id < id {
                    return Ok(None);
                }
                ensure!(n.request_id == id && n.feedback.starts_with(NEEDS[id as usize - 1]));
                ensure!(id == 3 || u64::from(n.water) > self.old);
                self.needs = id;
            }
            DrinkTarget => {
                if !self.sent {
                    return Ok(self.once(Batch::Aim([25.5, 48., 39.5])));
                }
                if !drink_target(g) {
                    return Ok(None);
                }
            }
            Mark(label) => {
                if !p.ready || !self.observe(g, label)? {
                    return Ok(None);
                }
                self.book.mark(g, label)?;
            }
            Photo(i) => {
                ensure!(self.captures == i);
                if !p.ready {
                    return Ok(None);
                }
                self.check_view(&p, i)?;
                if !p.saved {
                    self.scheduled = Some(SHOTS[i]);
                    return Ok(None);
                }
                ensure!(self.scheduled.take() == Some(SHOTS[i]));
                self.captures += 1;
            }
            Pause => {
                self.next();
                return Ok(Some(Send::Batch(Batch::Key(Key::Escape))));
            }
            Stop => {
                if f.flow == Flow::Stopping {
                    return Ok(None);
                }
                ensure!(
                    f.flow == Flow::Home
                        && panel == Panel::Home
                        && !f.connected
                        && !f.local_running
                        && !f.shutdown_pending
                );
                self.stops += 1;
            }
        }
        self.next();
        Ok(None)
    }
}
use observe::{drink_target, facts, preview, pumping, stopped, target};
