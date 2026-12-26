//! Derived broad phase. hecs owns the facts, never expose a mutable component
//! outside update(): the next mover must see a crossing in the same tick.
use super::*;
use hecs::Entity;

mod decision;
mod hearing;
mod sight;
mod spatial;
mod steering;
pub(super) use hearing::Emitter;
use hearing::Hearing;
use sight::Sight;
use spatial::cell;
use steering::Steering;

const PERIOD: u64 = 6;

#[derive(Default)]
pub(super) struct Npcs {
    world: hecs::World,
    cells: HashMap<[i32; 2], Vec<Entity>>,
    // Stable identities never change with movement or sleep. Restored v2
    // records are unique, but may occupy either generated namespace.
    ids: BTreeSet<u32>,
    uuids: BTreeSet<[u8; 16]>,
    last_emitter: u32,
    #[cfg(test)]
    routes: steering::Stats,
    #[cfg(test)]
    noise_stats: hearing::Stats,
    #[cfg(test)]
    visits: std::sync::atomic::AtomicUsize,
}

impl Npcs {
    pub(super) fn has_uuid(&self, uuid: &[u8; 16]) -> bool {
        self.uuids.contains(uuid)
    }

    pub(super) fn accepts(&self, id: u32, uuid: [u8; 16]) -> bool {
        (self.world.len() as usize) < crate::entity_data::MAX_ENTITIES
            && !self.ids.contains(&id)
            && !self.uuids.contains(&uuid)
    }

    pub(super) fn spawn(&mut self, (npc,): (Npc,)) -> Entity {
        self.ids.insert(npc.actor.id);
        self.uuids.insert(npc.uuid);
        let key = cell(npc.body.position);
        let handle = self.world.spawn((
            npc,
            None::<Sighting>,
            Hearing::default(),
            Steering::default(),
        ));
        self.cells.entry(key).or_default().push(handle);
        handle
    }

    pub(super) fn clear(&mut self) {
        self.world.clear();
        self.ids.clear();
        self.uuids.clear();
        self.cells.clear();
        self.last_emitter = 0;
    }

    fn unlink(&mut self, key: [i32; 2], handle: Entity) {
        let bucket = self.cells.get_mut(&key).expect("missing NPC cell");
        let index = bucket
            .iter()
            .position(|&h| h == handle)
            .expect("missing NPC");
        bucket.swap_remove(index);
        if bucket.is_empty() {
            self.cells.remove(&key);
        }
    }

    pub(super) fn despawn(&mut self, handle: Entity) {
        let (key, id, uuid) = {
            let n = self.npc(handle);
            (cell(n.body.position), n.actor.id, n.uuid)
        };
        self.ids.remove(&id);
        self.uuids.remove(&uuid);
        self.unlink(key, handle);
        self.world.despawn(handle).expect("indexed NPC");
    }

    pub(super) fn update(&mut self, handle: Entity, change: impl FnOnce(&mut Npc)) {
        let n = self
            .world
            .query_one_mut::<&mut Npc>(handle)
            .expect("indexed NPC");
        let old = cell(n.body.position);
        change(n);
        n.actor.position = n.body.position;
        let new = cell(n.body.position);
        if old != new {
            self.unlink(old, handle);
            self.cells.entry(new).or_default().push(handle);
        }
    }

    pub(super) fn npc(&self, handle: Entity) -> hecs::Ref<'_, Npc> {
        self.world.get::<&Npc>(handle).expect("indexed NPC")
    }

    // Only persistence and tests need a full scan.
    pub(super) fn all(&self) -> hecs::QueryBorrow<'_, &Npc> {
        self.world.query::<&Npc>()
    }

    #[cfg(test)]
    pub(super) fn visits(&self) -> usize {
        self.visits.load(std::sync::atomic::Ordering::Relaxed)
    }
    pub(super) fn len(&self) -> u32 {
        self.world.len()
    }
    #[cfg(test)]
    pub(super) fn is_empty(&self) -> bool {
        self.world.is_empty()
    }
    #[cfg(test)]
    pub(super) fn handles(&self) -> Vec<Entity> {
        self.world.query::<Entity>().iter().collect()
    }
}

const MEMORY_TICKS: u64 = 4 * TICKS_PER_SECOND;
const ARRIVAL: f32 = 0.25;

// A static observation shared by sight and hearing. Never save it or
// resolve a remembered point to a live pose.
struct Sighting {
    player: u32,
    token: std::sync::Arc<()>,
    point: [f32; 3],
    tick: u64,
}

impl Sighting {
    fn active(
        &self,
        origin: [f32; 3],
        players: &HashMap<u32, Player>,
        tick: u64,
        ttl: u64,
    ) -> bool {
        tick - self.tick < ttl
            && players.get(&self.player).is_some_and(|p| {
                p.life_phase() == LifePhase::Alive
                    && std::sync::Arc::ptr_eq(&self.token, &p.actions.sight_token)
            })
            && distance(origin, self.point) > ARRIVAL
    }
}

// The two ranges overlap. An enemy can approach and hit on the same tick.
#[derive(Debug, PartialEq, Eq)]
pub(super) enum Pursuit {
    Idle,
    Approach,
    CloseIn,
    InReach,
}

impl Pursuit {
    const RANGE: f32 = 13.;

    pub(super) fn at(distance: f32, visible: impl FnOnce() -> bool) -> Self {
        if distance >= Self::RANGE || !visible() {
            Self::Idle
        } else if distance >= 1.65 {
            Self::Approach
        } else if distance > 1.25 {
            Self::CloseIn
        } else {
            Self::InReach
        }
    }
}

enum Intent {
    Idle,
    Investigate {
        point: [f32; 3],
        token: std::sync::Arc<()>,
    },
    Visible {
        player: u32,
        point: [f32; 3],
        pursuit: Pursuit,
        token: std::sync::Arc<()>,
    },
}

fn chest([x, y, z]: [f32; 3]) -> [f32; 3] {
    [x, y + 1., z]
}

impl VoxelWorld {
    pub(super) fn step_npcs(&mut self, occupants: &mut pedestrians::Occupants) {
        self.npcs
            .listen(&mut self.players, &self.terrain, self.tick);
        let due = self.npcs.scheduled(&self.players, self.tick);
        let sight = Sight {
            terrain: &self.terrain,
            frontier: &self.frontier,
            mode: self.mode,
        };
        let mut targets = decision::Targets::default();
        let mut moves = Vec::with_capacity(due.len());
        let mut requests = Vec::new();
        // Resolve sight and damage in ID order, including same-tick deaths.
        // NPC movement affects neither line of sight nor player positions.
        for (network_id, handle) in due {
            let (npc, memory, hearing, steering) = self
                .npcs
                .world
                .query_one_mut::<(&mut Npc, &mut Option<Sighting>, &mut Hearing, &mut Steering)>(
                    handle,
                )
                .expect("scheduled NPC");
            let intent = targets.decide(
                npc.body.position,
                memory,
                hearing,
                &self.players,
                &sight,
                self.tick,
            );
            let input = steering.prepare(npc, &intent, &self.terrain, self.tick);
            if let Some(since) = steering.waiting() {
                requests.push((since, moves.len()));
            }
            moves.push((network_id, handle, input));
            // Selection and damage share this tick's sight check. Neither body
            // nor terrain can change between them. Static goals cannot attack.
            match intent {
                Intent::Visible {
                    player,
                    pursuit: Pursuit::CloseIn | Pursuit::InReach,
                    ..
                } if self.tick >= npc.attack_tick + 30 => {
                    npc.attack_tick = self.tick;
                    self.players
                        .get_mut(&player)
                        .unwrap()
                        .hurt(injury::Damage::Enemy(self.mode));
                }
                _ => {}
            }
        }
        self.npcs
            .plan(requests, &mut moves, &self.terrain, self.tick);
        // Planning may rotate, actual motion and the live collision index never do.
        for (network_id, handle, input) in moves {
            let body = self.npcs.npc(handle).body;
            let obstacles = occupants.obstacles_for(&self.npcs, network_id, &body);
            self.npcs.update(handle, |npc| {
                pedestrians::step(
                    &mut npc.body,
                    input,
                    false,
                    &self.terrain,
                    obstacles,
                    Default::default(),
                    &self.frontier,
                );
                npc.actor.yaw = input.yaw;
            });
        }
    }
}

#[cfg(test)]
mod tests;
