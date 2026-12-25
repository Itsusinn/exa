//! Authoritative render-only volume tiles. Never insert these into collision Grid.
mod receive;
use exa_protocol::{
    distant_plan, DistantTileKey, AIR, MAX_CACHED_TILES, MAX_DISTANT_CACHE_BYTES, WORLD_HEIGHT,
};
use std::collections::{BTreeMap, BTreeSet};
use std::sync::Arc;

#[derive(Clone, Debug)]
pub struct Tile {
    pub revision: u64,
    pub mesh_revision: u64,
    pub blocks: Arc<[u8]>,
    last_used: u64,
}

#[derive(Default)]
pub struct DistantCache {
    pub epoch: u64,
    pub center: [i32; 2],
    pub tiles: BTreeMap<DistantTileKey, Tile>,
    pub desired: BTreeSet<DistantTileKey>,
    pub roots: Vec<DistantTileKey>,
    pub leaves: BTreeSet<DistantTileKey>,
    pub dirty: BTreeSet<DistantTileKey>,
    clock: u64,
}

impl DistantCache {
    pub fn view(&mut self, epoch: u64, center: [i32; 2]) -> bool {
        /* Pass the cache header and real planner to the verified transition.
         * Origin Rust: if epoch == 0 || epoch <= self.epoch || !valid_column(center) {
         *             return false;
         *         }
         *         let plan = distant_plan(center);
         *         self.epoch = epoch;
         *         self.center = center;
         */
        let Some(plan) = receive::view(
            &mut self.epoch,
            &mut self.center,
            &mut self.clock,
            epoch,
            center,
            distant_plan,
        ) else {
            return false;
        };
        self.roots = plan.roots;
        let previous = std::mem::replace(&mut self.desired, plan.nodes.into_iter().collect());
        self.leaves = plan.leaves;
        // The host may evict a non-wanted GPU mesh while retaining its raw tile.
        // Re-entering the plan must rebuild it even when the server's source
        // revision is unchanged (and a duplicate payload is correctly ignored).
        // Retain the raw cache and existing visual coverage, but don't build
        // work the host must reject. Re-entry below always queues it again.
        self.dirty.retain(|key| self.desired.contains(key));
        for key in self.desired.difference(&previous) {
            if self.tiles.contains_key(key) {
                self.dirty.insert(*key);
            }
        }
        /* The view transition now advances the stamp.
         * Origin Rust: self.clock += 1;
         */

        for (key, tile) in &mut self.tiles {
            if self.desired.contains(key) {
                tile.last_used = self.clock;
            }
        }
        let roots: BTreeSet<_> = self.roots.iter().copied().collect();
        self.tiles.retain(|key, _| {
            roots.contains(&DistantTileKey {
                origin: key.origin.map(|v| v.div_euclid(512) * 512),
                stride: 32,
            })
        });
        // Retain older fine children until their coarser replacement is ready.
        // Closed tile borders have no mesh dependency on the current neighbor LOD.
        self.prune();
        true
    }

    pub fn insert(
        &mut self,
        epoch: u64,
        key: DistantTileKey,
        revision: u64,
        blocks: Vec<u8>,
    ) -> bool {
        /* Cache lookups are native. Only install the returned payload and stamp.
         * Origin Rust: if epoch == 0
         *             || epoch != self.epoch
         *             || !self.desired.contains(&key)
         *             || !valid_distant_tile(key, &blocks)
         *             || self
         *                 .tiles
         *                 .get(&key)
         *                 .is_some_and(|old| revision <= old.revision)
         *         {
         *             return false;
         *         }
         *         self.clock += 1;
         */
        let desired = self.desired.contains(&key);
        let previous = self.tiles.get(&key).map(|old| old.revision);
        let incoming = receive::Incoming {
            epoch,
            key,
            revision,
            blocks,
        };
        let Some((message, stamp)) =
            incoming.accept(self.epoch, desired, previous, &mut self.clock)
        else {
            return false;
        };
        let receive::Incoming {
            key,
            revision,
            blocks,
            ..
        } = message;
        self.tiles.insert(
            key,
            Tile {
                revision,
                mesh_revision: stamp,
                blocks: blocks.into(),
                last_used: stamp,
            },
        );
        self.dirty.insert(key);
        self.prune();
        true
    }

    fn prune(&mut self) {
        // Membership in the current roots is pruned once per view, not by scanning
        // every cached tile against 81 roots for each incoming payload.
        while self.tiles.len() > MAX_CACHED_TILES || self.raw_bytes() > MAX_DISTANT_CACHE_BYTES {
            let oldest = self
                .tiles
                .iter()
                .filter(|(key, _)| !self.desired.contains(*key))
                .min_by_key(|(key, tile)| (tile.last_used, **key))
                .map(|(key, _)| *key);
            // The protocol plan has <=1024 nodes, each <=32768 bytes; all current
            // tiles therefore fit below both hard limits without evicting coverage.
            let Some(oldest) = oldest else {
                break;
            };
            self.tiles.remove(&oldest);
        }
        self.dirty.retain(|key| self.tiles.contains_key(key));
    }

    pub fn raw_bytes(&self) -> usize {
        self.tiles.values().map(|t| t.blocks.len()).sum()
    }

    /// Fine authoritative data may supplement near AO, never near face culling.
    pub fn fine_block(&self, p: [i32; 3]) -> u8 {
        if !(0..WORLD_HEIGHT).contains(&p[1]) {
            return AIR;
        }
        let key = DistantTileKey {
            origin: [p[0].div_euclid(16) * 16, p[2].div_euclid(16) * 16],
            stride: 1,
        };
        if !self.desired.contains(&key) {
            return 255;
        }
        self.tiles.get(&key).map_or(255, |tile| {
            tile.blocks[p[0].rem_euclid(16) as usize
                + 16 * (p[2].rem_euclid(16) as usize + 16 * p[1] as usize)]
        })
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use exa_protocol::{distant_tile_block_count, STONE};

    #[test]
    fn epochs_bounds_revisions_and_retained_tile_identity() {
        let mut cache = DistantCache::default();
        let key = DistantTileKey {
            origin: [-16, -16],
            stride: 1,
        };
        assert!(!cache.view(0, [0, 0]));
        assert!(cache.view(1, [-1, -1]));
        let data = vec![STONE; distant_tile_block_count(key).unwrap()];
        assert!(!cache.insert(0, key, 1, data.clone()));
        assert!(!cache.insert(1, key, 1, vec![STONE]));
        assert!(cache.insert(1, key, 2, data.clone()));
        assert!(!cache.insert(1, key, 1, data.clone()));
        assert!(!cache.insert(1, key, 2, data));
        let stamp = cache.tiles[&key].mesh_revision;
        assert_eq!(cache.fine_block([-1, 12, -1]), STONE);
        assert!(cache.view(2, [0, -1]));
        assert_eq!(cache.tiles[&key].mesh_revision, stamp);
        assert!(cache.dirty.contains(&key));
        assert!(!cache.view(1, [0, 0]));
        assert!(cache.view(3, [1000, 1000]));
        assert!(cache.tiles.is_empty());
        assert!(cache.dirty.is_empty());
    }

    /* Exercise the native boundary of the verified transition.
     * Origin Rust: <none; new executable code>
     */
    #[test]
    fn rejected_views_and_tiles_leave_cached_bytes_and_stamp_untouched() {
        let mut cache = DistantCache::default();
        let key = DistantTileKey {
            origin: [0, 0],
            stride: 1,
        };
        assert!(cache.view(8, [0, 0]));
        assert!(cache.insert(8, key, 0, vec![STONE; 32768]));
        cache.dirty.clear();
        let clock = cache.clock;
        let bytes = cache.tiles[&key].blocks.clone();
        assert!(!cache.view(9, [2048, 0]));
        assert!(!cache.view(8, [-1, -1]));
        assert_eq!((cache.epoch, cache.center), (8, [0, 0]));
        for epoch in [7, 9] {
            assert!(!cache.insert(epoch, key, u64::MAX, vec![AIR; 32768]));
        }
        let mut bad = vec![AIR; 32768];
        bad[32767] = 57;
        assert!(!cache.insert(8, key, 1, bad));
        assert_eq!(cache.clock, clock);
        assert!(Arc::ptr_eq(&bytes, &cache.tiles[&key].blocks));
        assert!(cache.dirty.is_empty());
        assert!(cache.insert(8, key, u64::MAX, vec![AIR; 32768]));
        assert_eq!(cache.tiles[&key].mesh_revision, clock + 1);
        assert!(!cache.insert(8, key, 0, vec![STONE; 32768]));
    }

    #[test]
    fn malformed_updates_through_client_apply_preserve_cache_and_near_mesh_queue() {
        use crate::voxel::Client3d;
        use exa_protocol::ServerMessage;

        let mut client = Client3d::default();
        client.apply(ServerMessage::DistantView {
            epoch: 5,
            center: [0, 0],
        });
        let key = DistantTileKey {
            origin: [0, 0],
            stride: 1,
        };
        let tile = |revision, blocks| ServerMessage::DistantTile {
            epoch: 5,
            key,
            revision,
            blocks,
        };
        let neighbor = [16, 0, 0];
        client.apply(ServerMessage::Chunk3d {
            origin: neighbor,
            blocks: vec![AIR; 4096],
        });
        client.apply(tile(7, vec![STONE; 32768]));
        client.distant.dirty.clear();
        client.dirty_chunks.clear();
        let stamp = client.distant.clock;
        let original = client.distant.tiles[&key].blocks.clone();
        for mut blocks in [vec![AIR; 32767], vec![AIR; 32769], vec![AIR; 32768]] {
            if blocks.len() == 32768 {
                blocks[16384] = 57;
            }
            client.apply(tile(8, blocks));
            let cached = &client.distant.tiles[&key];
            assert_eq!(cached.revision, 7);
            assert_eq!((cached.mesh_revision, cached.last_used), (stamp, stamp));
            assert!(Arc::ptr_eq(&original, &cached.blocks));
            assert_eq!(client.distant.clock, stamp);
            assert!(client.distant.dirty.is_empty());
            assert!(client.dirty_chunks.is_empty());
        }
        client.apply(tile(8, vec![51; 32768]));
        let cached = &client.distant.tiles[&key];
        assert_eq!((cached.revision, cached.mesh_revision), (8, stamp + 1));
        assert_eq!(&*cached.blocks, &[51; 32768]);
        assert!(client.distant.dirty.contains(&key));
        assert!(client.dirty_chunks.contains(&neighbor));
    }

    #[test]
    fn every_current_plan_fits_the_cache_without_dropping_desired_tiles() {
        let mut cache = DistantCache::default();
        for (epoch, center) in [(1, [0, 0]), (2, [17, -19]), (3, [-31, 33])] {
            assert!(cache.view(epoch, center));
            let wanted: Vec<_> = cache.desired.iter().copied().collect();
            for key in wanted {
                if !cache.tiles.contains_key(&key) {
                    assert!(cache.insert(
                        epoch,
                        key,
                        0,
                        vec![AIR; distant_tile_block_count(key).unwrap()]
                    ));
                }
            }
            assert!(cache
                .desired
                .iter()
                .all(|key| cache.tiles.contains_key(key)));
            assert!(cache.tiles.len() <= MAX_CACHED_TILES);
            assert!(cache.raw_bytes() <= MAX_DISTANT_CACHE_BYTES);
        }
    }

    #[test]
    fn returning_to_cached_tile_requeues_geometry_without_a_new_source_revision() {
        let mut cache = DistantCache::default();
        let key = DistantTileKey {
            origin: [0, 0],
            stride: 1,
        };
        cache.view(1, [0, 0]);
        assert!(cache.insert(1, key, 7, vec![STONE; 32768]));
        let stamp = cache.tiles[&key].mesh_revision;
        assert!(cache.dirty.contains(&key)); // Queued when the player leaves.
        cache.view(2, [10, 0]);
        assert!(!cache.desired.contains(&key));
        assert!(cache.tiles.contains_key(&key));
        assert!(!cache.dirty.contains(&key));
        cache.view(3, [0, 0]);
        assert!(cache.desired.contains(&key));
        assert!(cache.dirty.contains(&key));
        assert_eq!(cache.tiles[&key].mesh_revision, stamp);
        assert!(!cache.insert(3, key, 7, vec![STONE; 32768]));
        assert!(cache.dirty.contains(&key));
        cache.dirty.remove(&key); // Uploaded; the host can evict it on the next view.
        cache.view(4, [10, 0]);
        assert!(!cache.dirty.contains(&key));
        cache.view(5, [0, 0]);
        assert!(cache.dirty.contains(&key));
        assert_eq!(cache.tiles[&key].mesh_revision, stamp);
    }
}
