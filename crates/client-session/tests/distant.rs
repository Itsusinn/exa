//! Real QUIC validation of render-only terrain, authority edits and view epochs.
//! Server unit tests cover queue backpressure and generation-budget internals.
use exa_client_state::voxel::Client3d;
use exa_protocol::*;
use std::{collections::BTreeSet, time::Duration};

#[path = "support/loopback.rs"]
mod loopback;
#[path = "support/online.rs"]
mod online;
#[path = "distant/stream.rs"]
mod stream;

#[test]
fn shared_hierarchy_partitions_the_horizon_and_preserves_the_fine_guard() {
    fn walk(
        key: DistantTileKey,
        nodes: &BTreeSet<DistantTileKey>,
        leaves: &BTreeSet<DistantTileKey>,
        visited: &mut BTreeSet<DistantTileKey>,
    ) {
        assert!(
            nodes.contains(&key) && visited.insert(key),
            "each planned node has exactly one parent"
        );
        assert_eq!(key.origin[0].rem_euclid(key.span()), 0);
        assert_eq!(key.origin[1].rem_euclid(key.span()), 0);
        if leaves.contains(&key) {
            return;
        }
        assert!(key.stride > 1, "a finest node cannot split");
        let children = key.children().expect("non-leaf node has four children");
        assert_eq!(children.len(), 4);
        let mut area = 0;
        for child in children {
            assert_eq!(child.stride * 2, key.stride);
            assert!(child.origin[0] >= key.origin[0] && child.origin[1] >= key.origin[1]);
            assert!(child.origin[0] + child.span() <= key.origin[0] + key.span());
            assert!(child.origin[1] + child.span() <= key.origin[1] + key.span());
            area += child.span() * child.span();
            walk(child, nodes, leaves, visited);
        }
        assert_eq!(
            area,
            key.span() * key.span(),
            "children cover the complete parent area"
        );
    }
    for center in [[0, 0], [-1, -1], [31, -33], [1023, -1024]] {
        let plan = distant_plan(center);
        let nodes: BTreeSet<_> = plan.nodes.iter().copied().collect();
        assert_eq!(nodes.len(), plan.nodes.len());
        assert!(nodes.len() <= MAX_WANTED_TILES);
        assert_eq!(plan.roots.len(), 81);
        let mut visited = BTreeSet::new();
        for &key in &plan.roots {
            assert_eq!(key.stride, 32);
            walk(key, &nodes, &plan.leaves, &mut visited);
        }
        assert_eq!(visited, nodes, "no orphaned or overlapping hierarchy nodes");
        for dz in -4..=4 {
            for dx in -4..=4 {
                assert!(plan.leaves.contains(&DistantTileKey {
                    origin: [(center[0] + dx) * 16, (center[1] + dz) * 16],
                    stride: 1
                }));
            }
        }
        for dx in [-2048, 2048] {
            for dz in [-2048, 2048] {
                let point = [center[0] * 16 + 8 + dx, center[1] * 16 + 8 + dz];
                assert_eq!(
                    plan.roots
                        .iter()
                        .filter(|key| point[0] >= key.origin[0]
                            && point[0] < key.origin[0] + key.span()
                            && point[1] >= key.origin[1]
                            && point[1] < key.origin[1] + key.span())
                        .count(),
                    1,
                    "2km corner has exactly one root"
                );
            }
        }
    }
}

#[test]
fn superseded_views_and_revisions_cannot_replace_current_guard_facts() {
    let mut model = Client3d::default();
    let key = DistantTileKey {
        origin: [-16, -16],
        stride: 1,
    };
    let tile = |epoch, revision, block| ServerMessage::DistantTile {
        epoch,
        key,
        revision,
        blocks: vec![block; 32768],
    };
    model.apply(ServerMessage::DistantView {
        epoch: 1,
        center: [-1, -1],
    });
    model.apply(tile(1, 7, PLANK));
    model.apply(tile(1, 6, STONE));
    assert_eq!(model.distant.tiles[&key].blocks[0], PLANK);
    model.apply(ServerMessage::DistantView {
        epoch: 2,
        center: [-2, -1],
    });
    model.apply(tile(1, 100, STONE));
    assert_eq!(model.distant.tiles[&key].revision, 7);
    model.apply(tile(2, 8, AIR));
    assert_eq!(model.distant.tiles[&key].blocks[0], AIR);
    model.apply(ServerMessage::DistantView {
        epoch: 1,
        center: [100, 100],
    });
    assert_eq!((model.distant.epoch, model.distant.center), (2, [-2, -1]));
    assert!(
        model.terrain.blocks.is_empty(),
        "render payloads never enter the collision Grid"
    );
}

#[test]
fn multiple_complete_views_keep_render_cache_bounded_without_exploring() {
    let mut model = Client3d::default();
    for (step, center) in [[0, 0], [32, 32], [-33, -33], [96, -96], [-128, 128], [0, 0]]
        .into_iter()
        .enumerate()
    {
        let epoch = step as u64 + 1;
        model.apply(ServerMessage::DistantView { epoch, center });
        for key in distant_plan(center).nodes {
            model.apply(ServerMessage::DistantTile {
                epoch,
                key,
                revision: epoch,
                blocks: vec![STONE; distant_tile_block_count(key).unwrap()],
            });
            assert!(model.distant.tiles.len() <= MAX_CACHED_TILES);
            assert!(model.distant.raw_bytes() <= MAX_DISTANT_CACHE_BYTES);
            assert!(model.distant.desired.len() <= MAX_WANTED_TILES);
        }
        assert!(
            model
                .distant
                .desired
                .iter()
                .all(|key| model.distant.tiles.contains_key(key)),
            "budget must accommodate the complete desired view"
        );
        assert!(model.terrain.blocks.is_empty());
    }
}

#[tokio::test]
async fn distant_geometry_preserves_facts_without_expanding_collision_or_saved_exploration() {
    tokio::time::timeout(Duration::from_secs(240), stream::run())
        .await
        .expect("distant QUIC integration exceeded 240 seconds");
}
