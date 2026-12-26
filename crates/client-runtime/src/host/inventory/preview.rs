//! A held crosshair owns a temporary server subscription, never a slot ticket.
use super::*;
use crate::industry::{Crosshair, Harvest};

const DWELL: Duration = Duration::from_millis(300);
const TIMEOUT: Duration = Duration::from_secs(3);

#[derive(Clone, Copy, Debug, PartialEq)]
pub enum Preview<'a> {
    Aiming,
    Requesting,
    Failed,
    Contents {
        position: Position,
        used: usize,
        first: Option<(&'a str, u32)>,
    },
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
struct Key {
    scope: Scope,
    session: u64,
    player: u32,
    life: u32,
    position: Position,
    block: u8,
}

#[derive(Clone, Copy)]
enum Phase {
    Aim(Instant),
    Following { tick: Option<u64>, since: Instant },
    Failed,
}

pub(super) struct Watch {
    key: Key,
    phase: Phase,
}

impl Watch {
    fn active(&self) -> bool {
        matches!(self.phase, Phase::Following { .. })
    }
}

impl Host {
    fn preview_key(&self, aim: Crosshair) -> Option<Key> {
        let hit = aim.block?;
        let model = &self.session.model;
        if self.inventory.access.chest().is_some()
            || model.flying
            || model.dead()
            || model.hp <= 0
            || !model.ready
            || aim.actor.is_some()
            || aim.target != Some(Target::Container(hit.cell))
            || !matches!(hit.harvest, Some(Harvest::EmptyFirst { .. }))
            || model.terrain.get(hit.cell) != hit.block
        {
            return None;
        }
        Some(Key {
            scope: self.scope,
            session: self.session.generation,
            player: model.player_id,
            life: model.survival.as_ref().map_or(0, |s| s.life.generation),
            position: hit.cell,
            block: hit.block,
        })
    }

    pub(crate) fn cancel_preview(&mut self) {
        if let Access::Preview(watch) = &self.inventory.access {
            if watch.active() {
                self.session.container(ContainerCommand::Close);
            }
            self.inventory.access = Access::Closed;
        }
    }

    pub(crate) fn update_preview(
        &mut self,
        aim: Option<Crosshair>,
        now: Instant,
        tick_frame: bool,
    ) {
        let Some(key) = aim.and_then(|aim| self.preview_key(aim)) else {
            self.cancel_preview();
            return;
        };
        let watch = match &mut self.inventory.access {
            Access::Preview(watch) if watch.key == key => watch,
            _ => {
                self.cancel_preview();
                self.inventory.access = Access::Preview(Watch {
                    key,
                    phase: Phase::Aim(now),
                });
                return;
            }
        };
        match watch.phase {
            Phase::Aim(start) if tick_frame && now.duration_since(start) >= DWELL => {
                let position = key.position;
                let phase = if self
                    .session
                    .send_container(ContainerCommand::Open { position })
                    .is_ok()
                {
                    Phase::Following {
                        tick: self.session.model.online().and_then(|s| s.tick()),
                        since: now,
                    }
                } else {
                    Phase::Failed
                };
                watch.phase = phase;
            }
            Phase::Following { tick, since } => {
                let model = &self.session.model;
                if self.session.container_denied() || now.duration_since(since) >= TIMEOUT {
                    self.session.container(ContainerCommand::Close);
                    watch.phase = Phase::Failed;
                } else if model
                    .container
                    .as_ref()
                    .is_some_and(|c| c.position == key.position)
                {
                    let current = model.online().and_then(|s| s.tick());
                    if current > tick {
                        watch.phase = Phase::Following {
                            tick: current,
                            since: now,
                        };
                    }
                }
            }
            _ => {}
        }
    }

    pub(crate) fn preview(&self, aim: Crosshair, now: Instant) -> Option<Preview<'_>> {
        let key = self.preview_key(aim)?;
        let Access::Preview(watch) = &self.inventory.access else {
            return None;
        };
        if watch.key != key {
            return None;
        }
        Some(match watch.phase {
            Phase::Aim(_) => Preview::Aiming,
            Phase::Failed => Preview::Failed,
            Phase::Following { since, .. } if now.duration_since(since) >= TIMEOUT => {
                Preview::Failed
            }
            Phase::Following { .. } => {
                let model = &self.session.model;
                let Some(c) = model
                    .container
                    .as_ref()
                    .filter(|c| c.position == key.position)
                else {
                    return Some(Preview::Requesting);
                };
                Preview::Contents {
                    position: c.position,
                    used: c.items.len(),
                    first: c.items.first().map(|entry| {
                        let name = model
                            .item_registry
                            .as_ref()
                            .and_then(|r| r.get(&entry.item_id))
                            .map_or("未知物品", |d| d.name.as_str());
                        (name, entry.quantity)
                    }),
                }
            }
        })
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::industry::{ActorHint, BlockHint};
    use exa_protocol::{FurnitureFacing, FurnitureKind, CHEST};

    const A: Position = [2, 2, 2];
    const B: Position = [3, 2, 2];

    fn sample() -> (Host, Crosshair, Crosshair) {
        let mut h = Host::default();
        h.session.load_demo();
        let m = &mut h.session.model;
        m.terrain = exa_simulation::grid::Grid::empty();
        let mut aim = |cell, block| {
            m.terrain.set(cell, block);
            let mut hit = Crosshair::default();
            hit.target = Some(Target::Container(cell));
            hit.block = Some(BlockHint {
                cell,
                block,
                harvest: Some(Harvest::EmptyFirst { bag_full: false }),
                place: None,
            });
            hit
        };
        let a = aim(A, CHEST);
        let b = aim(B, FurnitureKind::Shelf.block(FurnitureFacing::PosX));
        (h, a, b)
    }

    #[test]
    fn each_target_requires_uninterrupted_dwell_and_failed_sends_do_not_retry() {
        let (mut h, a, b) = sample();
        let now = Instant::now();
        h.update_preview(Some(a), now, true);
        h.update_preview(Some(b), now + DWELL / 2, false);
        assert_eq!(h.preview(a, now), None);
        h.update_preview(Some(b), now + DWELL, true);
        assert_eq!(h.preview(b, now + DWELL), Some(Preview::Aiming));
        // There is no transport in this fixture. An Open must fail without arming a ticket.
        h.update_preview(Some(b), now + DWELL * 2, true);
        assert_eq!(h.preview(b, now + DWELL * 2), Some(Preview::Failed));
        h.update_preview(Some(b), now + TIMEOUT, true);
        assert_eq!(h.preview(b, now + TIMEOUT), Some(Preview::Failed));
        assert!(h.inventory.access.chest().is_none() && h.session.model.container.is_none());
        h.update_preview(None, now + TIMEOUT, false);
        assert_eq!(h.preview(b, now + TIMEOUT), None);
    }

    #[test]
    fn stale_contents_are_hidden_before_any_action_can_use_them() {
        for change in 0..10 {
            let (mut h, mut a, b) = sample();
            let now = Instant::now();
            h.inventory.access = Access::Preview(Watch {
                key: h.preview_key(a).unwrap(),
                phase: Phase::Following {
                    tick: Some(7),
                    since: now,
                },
            });
            h.session.model.container = Some(ContainerSnapshot {
                position: A,
                revision: 2,
                items: vec![],
            });
            assert!(matches!(
                h.preview(a, now),
                Some(Preview::Contents { used: 0, .. })
            ));
            assert!(h.items(View::default()).storage().is_none());
            match change {
                0 => h.session.generation += 1,
                1 => h.session.model.player_id += 1,
                2 => h.scope = Scope::default(),
                3 => a.actor = Some(ActorHint::Obscured),
                4 => a.target = None,
                5 => h.session.model.flying = true,
                6 => h.session.model.hp = 0,
                7 => h.session.model.terrain.set(A, exa_protocol::AIR),
                8 => a = b,
                _ => {
                    assert_eq!(h.preview(a, now + TIMEOUT), Some(Preview::Failed));
                    h.update_preview(Some(a), now + TIMEOUT, true);
                    assert_eq!(h.preview(a, now + TIMEOUT), Some(Preview::Failed));
                    assert!(h.session.model.container.is_none());
                    continue;
                }
            }
            assert!(h.preview(a, now).is_none());
            h.update_preview(Some(a), now, false);
            assert!(h.session.model.container.is_none());
        }
    }
}
