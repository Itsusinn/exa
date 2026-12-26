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

fn cell_bounds(p: [f32; 3], range: f32) -> [[i32; 2]; 2] {
    [cell(p.map(|v| v - range)), cell(p.map(|v| v + range))]
}

impl Npcs {
    // Traverse X then Z even across the origin. Preserve the order inside
    // each cell so a listener cursor can resume at the next occupied slot.
    pub(super) fn buckets(&self, p: [f32; 3], range: f32) -> impl Iterator<Item = &[Entity]> {
        let [[x0, z0], [x1, z1]] = cell_bounds(p, range);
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
        self.buckets(p, range)
            .flatten()
            .filter_map(move |&h| self.in_range(h, p, range))
    }

    fn in_range(&self, h: Entity, p: [f32; 3], range: f32) -> Option<(Entity, hecs::Ref<'_, Npc>)> {
        #[cfg(test)]
        self.visits
            .fetch_add(1, std::sync::atomic::Ordering::Relaxed);
        let npc = self.npc(h);
        let q = npc.body.position;
        ((q[0] - p[0]).abs() <= range && (q[2] - p[2]).abs() <= range).then_some((h, npc))
    }

    // Only for consumers that restore network ID order. HashMap iteration
    // scans retained capacity even after a large population has gone away.
    fn visit_unordered(&self, p: [f32; 3], range: f32, mut visit: impl FnMut(Entity, &Npc)) {
        if self.cells.is_empty() {
            return;
        }
        let [[x0, z0], [x1, z1]] = cell_bounds(p, range);
        let area = (x1 - x0 + 1) as usize * (z1 - z0 + 1) as usize;
        if self.cells.capacity() > area {
            for (h, npc) in self.nearby(p, range) {
                visit(h, &npc);
            }
            return;
        }
        for (&[x, z], bucket) in &self.cells {
            if !(x0..=x1).contains(&x) || !(z0..=z1).contains(&z) {
                continue;
            }
            for &h in bucket {
                if let Some((h, npc)) = self.in_range(h, p, range) {
                    visit(h, &npc);
                }
            }
        }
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
            let position = p.character.body.position;
            self.visit_unordered(position, OUTER, |handle, n| {
                let d = distance(position, n.body.position);
                if d <= FULL || (d <= OUTER && u64::from(n.actor.id) % PERIOD == tick % PERIOD) {
                    due.insert(n.actor.id, handle);
                }
            });
        }
        due
    }

    pub(in crate::voxel) fn actors(&self, position: [f32; 3], players: &[Actor3d]) -> Vec<Actor3d> {
        let mut actors = players.to_vec();
        // Horizontal coverage includes vertical falls and the entire simulation
        // radius. The v2 archive already bounds all NPCs to 10,000 (see test).
        self.visit_unordered(position, SYNC, |_, n| actors.push(n.actor.clone()));
        actors[players.len()..].sort_unstable_by_key(|a| a.id);
        actors
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::voxel::npcs::tests::player;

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

    fn compare_with_full_scan(w: &VoxelWorld, observers: &[[f32; 3]]) {
        let npcs = &w.npcs;
        let candidates = |p, range| npcs.buckets(p, range).flatten().count();
        let scheduled_visits: usize = observers.iter().map(|&p| candidates(p, 32.)).sum();
        for tick in 0..12 {
            let mut expected = BTreeMap::new();
            for (handle, npc) in npcs.world.query::<(Entity, &Npc)>().iter() {
                let nearest = observers
                    .iter()
                    .map(|&p| distance(p, npc.body.position))
                    .fold(f32::INFINITY, f32::min);
                let id = npc.actor.id;
                if nearest <= 16. || (nearest <= 32. && u64::from(id) % 6 == tick % 6) {
                    expected.insert(id, handle);
                }
            }
            let before = npcs.visits();
            assert_eq!(npcs.scheduled(&w.players, tick), expected, "tick {tick}");
            assert_eq!(npcs.visits() - before, scheduled_visits);
        }

        let mut prefix = w.player_actors();
        prefix.reverse();
        for viewer in w.players.values() {
            let [x, _, z] = viewer.character.body.position;
            let mut expected = prefix.clone();
            for npc in npcs.all().iter() {
                let [nx, _, nz] = npc.body.position;
                if (nx - x).abs() <= 48. && (nz - z).abs() <= 48. {
                    expected.push(npc.actor.clone());
                }
            }
            expected[prefix.len()..].sort_by_key(|a| a.id);
            let p = viewer.character.body.position;
            let before = npcs.visits();
            assert_eq!(npcs.actors(p, &prefix), expected);
            assert_eq!(npcs.visits() - before, candidates(p, 48.));
        }
    }

    #[test]
    fn sparse_dense_and_remote_populations_match_nearest_alive_and_per_viewer_scans() {
        let mut w = VoxelWorld::fixture(42);
        w.npcs.clear();
        let observers = [[-8., 7., -4.], [12.25, 7., -4.5]];
        let _a = player(&mut w, 1, observers[0]);
        let _b = player(&mut w, 2, observers[1]);
        let _dead = player(&mut w, 3, [-200., 7., 8.]);
        w.players.get_mut(&3).unwrap().character.hp = 0;
        for (i, position) in [
            [-24., 7., -4.],
            [-24.01, 7., -4.],
            [-40., 7., -4.],
            [-40.01, 7., -4.],
            [13., 7., -4.],
            [-8., 39., -4.],
            [-8., 39.01, -4.],
            [-56., 95., -52.],
            [40., 95., 44.],
            [40.01, 7., 44.],
            [-200., 7., 8.],
        ]
        .into_iter()
        .enumerate()
        {
            w.spawn_test_npc(20 - i as u32, position);
        }
        assert!(w.npcs.cells.capacity() < 289);
        compare_with_full_scan(&w, &observers);

        for i in 0..900 {
            let x = (i % 30) as f32 * 4. - 60.;
            let z = (i / 30) as f32 * 4. - 60.;
            w.spawn_test_npc(1000 - i, [x, 7., z]);
        }
        assert!(w.npcs.cells.capacity() > 625);
        compare_with_full_scan(&w, &observers);

        for i in 0..4096 {
            w.spawn_test_npc(2000 + i, [1000. + i as f32 * 4., 7., -500.]);
        }
        compare_with_full_scan(&w, &observers);
        w.npcs.clear();
        compare_with_full_scan(&w, &observers);
        w.spawn_test_npc(1, observers[0]);
        assert!(w.npcs.cells.capacity() > 625);
        compare_with_full_scan(&w, &observers);
    }

    #[test]
    fn rounded_offsets_do_not_include_the_previous_cell_on_lower_edges() {
        let mut w = VoxelWorld::fixture(42);
        w.npcs.clear();
        let p = [32., 7., 48.];
        let _rx = player(&mut w, 1, p);
        // Subtracting a tiny negative rounds to the exact radius in f32.
        let west = w.spawn_test_npc(1, [-1e-7, 7., 48.]);
        let north = w.spawn_test_npc(2, [32., 7., -1e-7]);
        let edge = w.spawn_test_npc(3, [0., 7., 48.]);
        assert_eq!(w.npcs.npc(west).body.position[0] - p[0], -32.);
        assert_eq!(w.npcs.npc(north).body.position[2] - p[2], -48.);
        for extra_capacity in [0, 1000] {
            w.npcs.cells.reserve(extra_capacity);
            let before = w.npcs.visits();
            let due: Vec<_> = (0..6)
                .flat_map(|tick| w.npcs.scheduled(&w.players, tick).into_values())
                .collect();
            assert_eq!(due, [edge]);
            assert_eq!(w.npcs.visits() - before, 6);
            assert_eq!(
                w.npcs.actors(p, &[]),
                [west, edge].map(|h| w.npcs.npc(h).actor.clone())
            );
            assert_eq!(w.npcs.visits() - before, 8);
        }
    }
}
