//! Correlate local intents with independent world and inventory observations.
//! An edit has no receipt. Discard ambiguous evidence instead of chasing the current aim.
use super::{Flow, Frame, Scope};
use exa_client_session::session::Model;
use exa_protocol::{placed_block, CharacterLife, PlayerInventory, AIR, HOTBAR_SLOTS};
use std::time::{Duration, Instant};

#[cfg(test)]
mod tests;

type Cell = [i32; 3];
const TIMEOUT: Duration = Duration::from_millis(850);
const DROP_LIMIT: usize = 16;

#[derive(Debug, PartialEq)]
pub enum Contact {
    Mine { cell: Cell, item: String },
    Place { cell: Cell, item: String },
    Pickup { position: [f32; 3] },
}

/// Independent of the renderer's one-shot contact. Inventory deltas are observations, not edit receipts.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum ActionNotice {
    Waiting(&'static str),
    Problem(&'static str),
    Inventory(String),
}

#[derive(Default, Debug, PartialEq)]
pub struct Feedback {
    pub contact: Option<Contact>,
    pub hurt: bool,
}

#[derive(Copy, Clone, Eq, PartialEq)]
struct Owner {
    scope: Scope,
    generation: u64,
    source: u64,
    player: u32,
    life: Option<CharacterLife>,
}

impl Owner {
    fn read(f: &Frame<'_>) -> Option<Self> {
        let m = f.world;
        if f.flow != Flow::World
            || !f.connected
            || f.demo
            || !m.ready
            || m.dead()
            || m.hp <= 0
            || m.player_id == 0
            || f.seat_pending
            || !m.body.position.iter().all(|v| v.is_finite())
        {
            return None;
        }
        Some(Self {
            scope: f.scope,
            generation: f.generation,
            source: f.frontier_source?,
            player: m.player_id,
            life: m.survival.as_ref().map(|s| s.life),
        })
    }
}

fn distance2(a: [f32; 3], b: [f32; 3]) -> f32 {
    a.into_iter().zip(b).map(|(x, y)| (x - y).powi(2)).sum()
}

fn count(m: &Model, id: &str) -> i64 {
    m.inventory
        .slots
        .iter()
        .flatten()
        .filter(|row| row.item_id == id)
        .map(|row| i64::from(row.quantity))
        .sum()
}

fn entries(m: &Model, message: &str) -> usize {
    m.log.iter().filter(|line| line.text == message).count()
}

struct Drop {
    id: u32,
    position: [f32; 3],
    item: String,
    before: i64,
    message: String,
    seen: usize,
}

pub(super) enum Intent {
    Edit {
        target: Cell,
        face: Cell,
        place: bool,
        yaw: f32,
    },
    Pickup,
}

enum Target {
    Edit {
        cells: Vec<Cell>,
        expected: (Cell, u8),
        item: String,
        before: PlayerInventory,
        place: bool,
    },
    Pickup(Vec<Drop>),
}

impl Target {
    fn read(m: &Model, intent: Intent) -> Option<Self> {
        match intent {
            Intent::Pickup => {
                let mut drops = Vec::new();
                for d in m
                    .ground_items()
                    .iter()
                    .filter(|d| distance2(d.position, m.body.position) < 4.)
                {
                    if drops.len() == DROP_LIMIT {
                        return None;
                    }
                    let message = format!(
                        "Player {} picked up {}.",
                        m.player_id,
                        m.item_label(&d.item_id)
                    );
                    drops.push(Drop {
                        id: d.id,
                        position: d.position,
                        item: d.item_id.clone(),
                        before: count(m, &d.item_id),
                        seen: entries(m, &message),
                        message,
                    });
                }
                (!drops.is_empty()).then_some(Self::Pickup(drops))
            }
            Intent::Edit {
                target,
                face,
                place,
                yaw,
            } => {
                let registry = m.item_registry.as_ref()?;
                let (cells, item, expected) = if place {
                    let slot = usize::from(m.inventory.selected);
                    if slot >= HOTBAR_SLOTS {
                        return None;
                    }
                    let row = m.inventory.slots.get(slot)?.as_ref()?;
                    let block = placed_block(registry.item_block(&row.item_id)?, yaw);
                    let cell = std::array::from_fn(|i| target[i] + face[i]);
                    let mut cells = Vec::with_capacity(6);
                    for axis in 0..3 {
                        for sign in [-1, 1] {
                            let mut c = target;
                            c[axis] = c[axis].checked_add(sign)?;
                            if m.terrain.get(c) == AIR {
                                cells.push(c);
                            }
                        }
                    }
                    if row.quantity == 0 || !cells.contains(&cell) {
                        return None;
                    }
                    (cells, row.item_id.as_str(), (cell, block))
                } else {
                    let block = m.terrain.get(target);
                    (vec![target], registry.block_item_id(block)?, (target, AIR))
                };
                Some(Self::Edit {
                    cells,
                    expected,
                    item: item.into(),
                    before: m.inventory.clone(),
                    place,
                })
            }
        }
    }

    fn check(&self, m: &Model, received: bool) -> Decision {
        match self {
            Self::Edit {
                cells,
                expected,
                item,
                before,
                place,
            } => {
                let mut hit = None;
                for &cell in cells {
                    let actual = m.terrain.get(cell);
                    if actual != AIR
                        && m.item_registry
                            .as_ref()
                            .and_then(|r| r.block_item_id(actual))
                            != Some(item.as_str())
                    {
                        return Decision::Reject;
                    }
                    if (actual != AIR) == *place && hit.replace(cell).is_some() {
                        return Decision::Reject;
                    }
                }
                if !received {
                    return Decision::Wait;
                }
                if !single_change(before, &m.inventory, item, *place) {
                    return Decision::Reject;
                }
                let Some(cell) = hit else {
                    return Decision::Wait;
                };
                if (cell, m.terrain.get(cell)) != *expected {
                    return Decision::Reject;
                }
                Decision::Emit(if *place {
                    Contact::Place {
                        cell,
                        item: item.clone(),
                    }
                } else {
                    Contact::Mine {
                        cell,
                        item: item.clone(),
                    }
                })
            }
            Self::Pickup(drops) => {
                if !received {
                    return Decision::Wait;
                }
                let mut matches = drops.iter().filter(|d| {
                    count(m, &d.item) == d.before + 1
                        && entries(m, &d.message) > d.seen
                        && !m.ground_view().contains_id(d.id)
                });
                match (matches.next(), matches.next()) {
                    (Some(d), None) => Decision::Emit(Contact::Pickup {
                        position: d.position,
                    }),
                    _ => Decision::Reject,
                }
            }
        }
    }
}

// One edit changes exactly one stack. Placement must consume the clicked slot.
fn single_change(
    before: &PlayerInventory,
    after: &PlayerInventory,
    item: &str,
    place: bool,
) -> bool {
    let mut changed = before
        .slots
        .iter()
        .zip(&after.slots)
        .enumerate()
        .filter(|(_, (a, b))| a != b);
    let Some((index, (a, b))) = changed.next() else {
        return false;
    };
    if changed.next().is_some() || (place && index != usize::from(before.selected)) {
        return false;
    }
    let (more, less) = if place { (a, b) } else { (b, a) };
    let Some(row) = more else { return false };
    row.item_id == item
        && row.instance.is_none()
        && match less {
            None => row.quantity == 1,
            Some(other) => {
                other.stacks_with(row) && other.quantity.checked_add(1) == Some(row.quantity)
            }
        }
}

enum Decision {
    Wait,
    Reject,
    Emit(Contact),
}

struct Observation {
    target: Target,
    revision: u64,
}

enum Evidence {
    Tracking(Observation),
    // Overlapping commands or no unique candidate. Only a timeout is meaningful.
    Ambiguous,
    // Another notice owns the HUD. Keep the deadline to guard against late changes.
    Superseded,
}

struct Window {
    until: Instant,
    status: String,
    previous_error: String,
    unresolved: &'static str,
    evidence: Evidence,
}

#[derive(Default)]
pub(super) struct Observer {
    previous: Option<(Owner, [f32; 3], i32)>,
    window: Option<Window>,
    pub output: Feedback,
    pub notice: Option<(Instant, ActionNotice)>,
}

impl Observer {
    pub fn report(&mut self, notice: ActionNotice, now: Instant) {
        self.notice = Some((now, notice));
        if let Some(window) = &mut self.window {
            window.evidence = Evidence::Superseded;
        }
    }

    pub fn observe(&mut self, f: &Frame<'_>, intent: Intent, now: Instant) {
        let Some(owner) = Owner::read(f) else { return };
        let m = f.world;
        let overlap = self.window.as_ref().is_some_and(|w| now < w.until);
        let (waiting, unresolved) = match intent {
            Intent::Pickup => (
                "拾取已提交，等待同步…",
                "拾取未确认 · 靠近物品，检查背包空位",
            ),
            Intent::Edit { place: true, .. } => {
                ("放置已提交，等待同步…", "放置未确认 · 核对目标和快捷栏")
            }
            Intent::Edit { place: false, .. } => {
                ("采集已提交，等待同步…", "采集未确认 · 核对目标和背包")
            }
        };
        let observation = if overlap {
            None
        } else {
            Target::read(m, intent).map(|target| Observation {
                target,
                revision: m.inventory.revision,
            })
        };
        self.notice = Some((now, ActionNotice::Waiting(waiting)));
        self.previous = Some((owner, m.body.position, m.hp));
        self.window = Some(Window {
            until: now + TIMEOUT,
            status: f.status.into(),
            previous_error: m.container_error.clone(),
            unresolved,
            evidence: observation.map_or(Evidence::Ambiguous, Evidence::Tracking),
        });
    }

    pub fn advance(&mut self, f: &Frame<'_>, now: Instant) {
        let Some(owner) = Owner::read(f) else {
            *self = Self::default();
            return;
        };
        let m = f.world;
        self.output = Feedback::default();
        let last = self.previous.replace((owner, m.body.position, m.hp));
        let Some((id, pos, hp)) = last else { return };
        if id != owner || distance2(pos, m.body.position) > 4. {
            self.window = None;
            self.notice = None;
            return;
        }
        self.output.hurt = m.hp < hp;
        let Some(mut w) = self.window.take() else {
            return;
        };
        if f.status != w.status
            || (!m.container_error.is_empty() && m.container_error != w.previous_error)
        {
            // The HUD shows new server errors separately. A stale error may precede a valid edit.
            self.notice = None;
            return;
        }
        if matches!(w.evidence, Evidence::Superseded) {
            if now < w.until {
                self.window = Some(w);
            }
            return;
        }
        let unresolved = w.unresolved;
        if now >= w.until {
            self.notice = Some((now, ActionNotice::Problem(unresolved)));
            return;
        }
        if m.container_error.is_empty() {
            w.previous_error.clear();
        }
        let Evidence::Tracking(obs) = &w.evidence else {
            self.window = Some(w);
            return;
        };
        let decision = match m.inventory.revision.checked_sub(obs.revision) {
            Some(diff @ 0..=1) => obs.target.check(m, diff == 1),
            _ => Decision::Reject,
        };
        match decision {
            Decision::Emit(hit) if m.container_error.is_empty() => {
                let text = match &hit {
                    Contact::Mine { item, .. } => {
                        format!("采集 · 背包 {} +1", crate::item_name(m, item))
                    }
                    Contact::Place { item, .. } => {
                        format!("放置 · 背包 {} −1", crate::item_name(m, item))
                    }
                    Contact::Pickup { .. } => "已拾取 · 物品已入包".into(),
                };
                self.notice = Some((now, ActionNotice::Inventory(text)));
                self.output.contact = Some(hit);
            }
            Decision::Wait => self.window = Some(w),
            _ => self.notice = Some((now, ActionNotice::Problem(unresolved))),
        }
    }
}
