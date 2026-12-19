//! Derived broad phase. hecs owns the facts, never expose a mutable component
//! outside update(): the next mover must see a crossing in the same tick.
use super::*;
use hecs::Entity;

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
    #[cfg(test)]
    visits: std::sync::atomic::AtomicUsize,
}

impl Npcs {
    pub(super) fn spawn(&mut self, (npc,): (Npc,)) -> Entity {
        let key = cell(npc.body.position);
        let handle = self.world.spawn((npc,));
        self.cells.entry(key).or_default().push(handle);
        handle
    }

    pub(super) fn clear(&mut self) {
        self.world.clear();
        self.cells.clear();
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
        let key = cell(self.npc(handle).body.position);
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
        let range = 2. + body.velocity[1].max(0.) * exa_simulation::DT;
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
            for (handle, n) in self.nearby(p.body.position, OUTER) {
                let d = distance(p.body.position, n.body.position);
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

impl VoxelWorld {
    pub(super) fn step_npcs(&mut self, occupants: &[(u32, [f32; 3])]) {
        for (network_id, handle) in self.npcs.scheduled(&self.players, self.tick) {
            let npc = self.npcs.npc(handle);
            let mut attack_tick = npc.attack_tick;
            let target = self
                .players
                .iter()
                .filter(|(_, p)| p.hp > 0)
                .min_by(|a, b| {
                    distance(a.1.body.position, npc.body.position)
                        .total_cmp(&distance(b.1.body.position, npc.body.position))
                        .then(a.0.cmp(b.0))
                });
            let mut input = PlayerInput::default();
            if let Some((&id, p)) = target {
                let d = distance(p.body.position, npc.body.position);
                let a = [
                    npc.body.position[0],
                    npc.body.position[1] + 1.0,
                    npc.body.position[2],
                ];
                let b = [
                    p.body.position[0],
                    p.body.position[1] + 1.0,
                    p.body.position[2],
                ];
                let pursuit = Pursuit::at(d, || clear_line_grid(a, b, &self.terrain));
                if pursuit != Pursuit::Idle {
                    input.yaw = (p.body.position[0] - npc.body.position[0])
                        .atan2(npc.body.position[2] - p.body.position[2]);
                    if matches!(pursuit, Pursuit::Approach | Pursuit::CloseIn) {
                        input.forward = 0.32;
                    }
                    if matches!(pursuit, Pursuit::CloseIn | Pursuit::InReach)
                        && self.tick >= npc.attack_tick + 30
                    {
                        attack_tick = self.tick;
                        let p = self.players.get_mut(&id).unwrap();
                        p.hurt(injury::Damage::Enemy(self.mode));
                    }
                }
            }
            let obstacles = self.npcs.obstacles(network_id, npc.body, occupants);
            drop(npc);
            self.npcs.update(handle, |npc| {
                npc.attack_tick = attack_tick;
                exa_simulation::step_in_grid(&mut npc.body, input, &self.terrain, &obstacles);
                npc.actor.yaw = input.yaw;
            });
        }
    }
}

#[cfg(test)]
mod tests;
