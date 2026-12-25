//! Correlate local intents with independent world and inventory observations.
//! An edit has no receipt. Discard ambiguous evidence instead of chasing the current aim.
use super::{Flow, Frame, Scope};
use exa_client::session::Model;
use exa_protocol::{CharacterLife, AIR, HOTBAR_SLOTS};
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
    Edit { target: Option<Cell>, place: bool },
    Pickup,
}

enum Target {
    Edit {
        cells: Vec<Cell>,
        item: String,
        before: i64,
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
            Intent::Edit { target, place } => {
                let target = target?;
                let registry = m.item_registry.as_ref()?;
                let (cells, item) = if place {
                    let slot = usize::from(m.inventory.selected);
                    if slot >= HOTBAR_SLOTS {
                        return None;
                    }
                    let row = m.inventory.slots.get(slot)?.as_ref()?;
                    registry.item_block(&row.item_id)?;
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
                    if row.quantity == 0 || cells.is_empty() {
                        return None;
                    }
                    (cells, row.item_id.as_str())
                } else {
                    let block = m.terrain.get(target);
                    (vec![target], registry.block_item_id(block)?)
                };
                Some(Self::Edit {
                    cells,
                    item: item.into(),
                    before: count(m, item),
                    place,
                })
            }
        }
    }

    fn check(&self, m: &Model, received: bool) -> Decision {
        match self {
            Self::Edit {
                cells,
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
                if count(m, item) - before != if *place { -1 } else { 1 } {
                    return Decision::Reject;
                }
                let Some(cell) = hit else {
                    return Decision::Wait;
                };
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
                        && !m.ground_items().iter().any(|live| live.id == d.id)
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

enum Decision {
    Wait,
    Reject,
    Emit(Contact),
}

struct Observation {
    target: Target,
    status: String,
    revision: u64,
}

struct Window {
    until: Instant,
    // None extends the ambiguity window after overlapping commands.
    observation: Option<Observation>,
}

#[derive(Default)]
pub(super) struct Observer {
    previous: Option<(Owner, [f32; 3], i32)>,
    window: Option<Window>,
    pub output: Feedback,
}

impl Observer {
    pub fn observe(&mut self, f: &Frame<'_>, intent: Intent, now: Instant) {
        let Some(owner) = Owner::read(f) else { return };
        let m = f.world;
        let overlap = self.window.as_ref().is_some_and(|w| now < w.until);
        let observation = if overlap {
            None
        } else {
            let Some(target) = Target::read(m, intent) else {
                self.window = None;
                return;
            };
            Some(Observation {
                target,
                status: f.status.into(),
                revision: m.inventory.revision,
            })
        };
        self.previous = Some((owner, m.body.position, m.hp));
        self.window = Some(Window {
            until: now + TIMEOUT,
            observation,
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
            return;
        }
        self.output.hurt = m.hp < hp;
        let Some(w) = self.window.take().filter(|w| now < w.until) else {
            return;
        };
        let Some(obs) = &w.observation else {
            self.window = Some(w);
            return;
        };
        if f.status != obs.status || !m.container_error.is_empty() {
            return;
        }
        let Some(diff @ 0..=1) = m.inventory.revision.checked_sub(obs.revision) else {
            return;
        };
        match obs.target.check(m, diff == 1) {
            Decision::Emit(hit) => self.output.contact = Some(hit),
            Decision::Wait => self.window = Some(w),
            Decision::Reject => (),
        }
    }
}
