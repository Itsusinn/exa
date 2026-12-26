//! The same horizontal cells supply collision, scheduling and replication.
//! Each consumer applies its own distance and activity rules.
use super::*;

const CELL: f32 = 4.;
const FULL: f32 = 16.;
const OUTER: f32 = 32.;
const SYNC: f32 = (VIEW_RADIUS * CHUNK_EDGE) as f32;

pub(super) fn cell([x, _, z]: [f32; 3]) -> [i32; 2] {
    [x, z].map(|v| (v / CELL).floor() as i32)
}

impl Npcs {
    // Traverse X then Z even across the origin. Preserve the order inside
    // each cell so a listener cursor can resume at the next occupied slot.
    pub(super) fn buckets(&self, p: [f32; 3], range: f32) -> impl Iterator<Item = &[Entity]> {
        let [x0, z0] = cell(p.map(|v| v - range));
        let [x1, z1] = cell(p.map(|v| v + range));
        (x0..=x1)
            .flat_map(move |x| (z0..=z1).map(move |z| [x, z]))
            .filter_map(|key| self.cells.get(&key).map(Vec::as_slice))
    }

    // No activity filter: sleeping actors still block movement, spawn and builds.
    pub(in crate::voxel) fn nearby(
        &self,
        p: [f32; 3],
        range: f32,
    ) -> impl Iterator<Item = (Entity, hecs::Ref<'_, Npc>)> {
        self.buckets(p, range).flatten().filter_map(move |&h| {
            #[cfg(test)]
            self.visits
                .fetch_add(1, std::sync::atomic::Ordering::Relaxed);
            let npc = self.npc(h);
            let q = npc.body.position;
            ((q[0] - p[0]).abs() <= range && (q[2] - p[2]).abs() <= range).then_some((h, npc))
        })
    }

    pub(in crate::voxel) fn equipment_blocked(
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

    // Select once from pre-NPC positions. Union by stable network ID, never
    // by transient hecs allocation order. A near observer always wins.
    pub(super) fn scheduled(
        &self,
        players: &HashMap<u32, Player>,
        tick: u64,
    ) -> BTreeMap<u32, Entity> {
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

    pub(in crate::voxel) fn actors(&self, position: [f32; 3], players: &[Actor3d]) -> Vec<Actor3d> {
        let mut actors = players.to_vec();
        // Horizontal coverage includes vertical falls and the entire simulation
        // radius. The v2 archive already bounds all NPCs to 10,000 (see test).
        actors.extend(self.nearby(position, SYNC).map(|(_, n)| n.actor.clone()));
        actors[players.len()..].sort_unstable_by_key(|a| a.id);
        actors
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn signed_buckets_include_boundary_candidates_before_horizontal_filtering() {
        let mut world = VoxelWorld::fixture(42);
        world.npcs.clear();
        let outer = world.spawn_test_npc(1, [4.5, 7., 4.]);
        let edge = world.spawn_test_npc(2, [4., 7., 4.]);
        let west = world.spawn_test_npc(3, [-4., 90., 0.]);
        let north = world.spawn_test_npc(4, [0., 7., -4.]);
        let corner = world.spawn_test_npc(5, [-4., 7., -4.]);
        let excluded = world.spawn_test_npc(6, [-4.01, 7., 0.]);
        let center = [0., 7., 0.];
        let candidates = |npcs: &Npcs| {
            npcs.buckets(center, 4.)
                .flatten()
                .copied()
                .collect::<Vec<_>>()
        };
        let nearby = |npcs: &Npcs| npcs.nearby(center, 4.).map(|(h, _)| h).collect::<Vec<_>>();
        assert_eq!(candidates(&world.npcs), [corner, west, north, outer, edge]);
        assert_eq!(nearby(&world.npcs), [corner, west, north, edge]);
        world.npcs.despawn(outer);
        world
            .npcs
            .update(excluded, |n| n.body.position = [-0.01, 7., 3.]);
        assert_eq!(
            candidates(&world.npcs),
            [corner, west, excluded, north, edge]
        );
        assert_eq!(nearby(&world.npcs), candidates(&world.npcs));
    }
}
