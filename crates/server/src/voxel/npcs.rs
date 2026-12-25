//! Derived broad phase. hecs owns the facts, never expose a mutable component
//! outside update(): the next mover must see a crossing in the same tick.
use super::*;
use hecs::Entity;

mod hearing;
mod sight;
mod steering;
pub(super) use hearing::Emitter;
use hearing::Hearing;
use sight::Sight;
use steering::Steering;

const CELL: f32 = 4.;
const FULL: f32 = 16.;
const OUTER: f32 = 32.;
const PERIOD: u64 = 6;
const SYNC: f32 = (VIEW_RADIUS * CHUNK_EDGE) as f32;

fn cell([x, _, z]: [f32; 3]) -> [i32; 2] {
    [x, z].map(|v| (v / CELL).floor() as i32)
}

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

    // No activity filter: sleeping actors still block movement, spawn and builds.
    pub(super) fn nearby(
        &self,
        p: [f32; 3],
        range: f32,
    ) -> impl Iterator<Item = (Entity, hecs::Ref<'_, Npc>)> {
        let [x0, z0] = cell(p.map(|v| v - range));
        let [x1, z1] = cell(p.map(|v| v + range));
        (x0..=x1)
            .flat_map(move |x| (z0..=z1).map(move |z| [x, z]))
            .filter_map(|key| self.cells.get(&key))
            .flatten()
            .filter_map(move |&h| {
                #[cfg(test)]
                self.visits
                    .fetch_add(1, std::sync::atomic::Ordering::Relaxed);
                let npc = self.npc(h);
                let q = npc.body.position;
                ((q[0] - p[0]).abs() <= range && (q[2] - p[2]).abs() <= range).then_some((h, npc))
            })
    }

    pub(super) fn equipment_blocked(
        &self,
        device: &Equipment,
        collides: impl Fn([f32; 3]) -> bool,
    ) -> bool {
        let bounds = exa_simulation::equipment::bounds(device);
        let center = std::array::from_fn(|i| (bounds.max[i] + bounds.min[i]) * 0.5);
        let half = (bounds.max[0] - bounds.min[0]).max(bounds.max[2] - bounds.min[2]) * 0.5;
        self.nearby(center, half + exa_simulation::RADIUS)
            .any(|(_, n)| collides(n.body.position))
    }

    pub(super) fn obstacles(
        &self,
        id: u32,
        body: Body,
        players: &[(u32, [f32; 3])],
    ) -> Vec<[f32; 3]> {
        // Rapier filters by desired.length() + 0.52 + two radii. Ordinary
        // fall, jump and sprint fit 2 m. Include restored upward velocities too.
        let range = 2. + exa_simulation::vehicle::pedestrian::rise_bound(&body);
        players
            .iter()
            .filter(|a| a.0 != id)
            .map(|a| a.1)
            .chain(
                self.nearby(body.position, range)
                    .filter(|(_, n)| n.actor.id != id)
                    .map(|(_, n)| n.body.position),
            )
            .collect()
    }

    // Select once from pre-NPC positions. Union by stable network ID, never
    // by transient hecs allocation order. A near observer always wins.
    fn scheduled(&self, players: &HashMap<u32, Player>, tick: u64) -> BTreeMap<u32, Entity> {
        let mut due = BTreeMap::new();
        for p in players
            .values()
            .filter(|p| p.life_phase() == LifePhase::Alive)
        {
            for (handle, n) in self.nearby(p.character.body.position, OUTER) {
                let d = distance(p.character.body.position, n.body.position);
                if d <= FULL || (d <= OUTER && u64::from(n.actor.id) % PERIOD == tick % PERIOD) {
                    due.insert(n.actor.id, handle);
                }
            }
        }
        due
    }

    pub(super) fn actors(&self, position: [f32; 3], players: &[Actor3d]) -> Vec<Actor3d> {
        let mut actors = players.to_vec();
        // Horizontal coverage includes vertical falls and the entire simulation
        // radius. The v2 archive already bounds all NPCs to 10,000 (see test).
        actors.extend(self.nearby(position, SYNC).map(|(_, n)| n.actor.clone()));
        actors[players.len()..].sort_unstable_by_key(|a| a.id);
        actors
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

fn decide(
    origin: [f32; 3],
    memory: &mut Option<Sighting>,
    hearing: &mut Hearing,
    players: &HashMap<u32, Player>,
    sight: &Sight<'_>,
    tick: u64,
) -> Intent {
    let visible = players
        .iter()
        .filter(|(_, p)| p.life_phase() == LifePhase::Alive)
        .filter_map(|(&id, p)| {
            let point = p.character.body.position;
            let d = distance(origin, point);
            let pursuit = Pursuit::at(d, || sight.clear(origin, id, point));
            (pursuit != Pursuit::Idle).then_some((d, id, p, pursuit))
        })
        .min_by(|a, b| a.0.total_cmp(&b.0).then(a.1.cmp(&b.1)));
    if let Some((_, player, p, pursuit)) = visible {
        hearing.dismiss(tick);
        let point = p.character.body.position;
        *memory = Some(Sighting {
            player,
            token: p.actions.sight_token.clone(),
            point,
            tick,
        });
        return Intent::Visible {
            player,
            point,
            pursuit,
            token: p.actions.sight_token.clone(),
        };
    }

    // Death can occur earlier in this same NPC pass, before the token
    // changes at the end of the tick. Check life but never read position here.
    if let Some(last) = memory
        .as_ref()
        .filter(|last| last.active(origin, players, tick, MEMORY_TICKS))
    {
        hearing.dismiss(tick);
        return Intent::Investigate {
            point: last.point,
            token: last.token.clone(),
        };
    }
    *memory = None;
    hearing.investigate(origin, players, tick)
}

impl VoxelWorld {
    pub(super) fn step_npcs(&mut self, occupants: &[(u32, [f32; 3])]) {
        self.npcs
            .listen(&mut self.players, &self.terrain, self.tick);
        let due = self.npcs.scheduled(&self.players, self.tick);
        let sight = Sight {
            terrain: &self.terrain,
            frontier: &self.frontier,
            mode: self.mode,
        };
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
            let intent = decide(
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
            let obstacles = self.npcs.obstacles(network_id, body, occupants);
            self.npcs.update(handle, |npc| {
                pedestrians::step(
                    &mut npc.body,
                    input,
                    false,
                    &self.terrain,
                    &obstacles,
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
