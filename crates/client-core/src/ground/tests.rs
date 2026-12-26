use super::*;
use crate::fixtures::catalog;
use exa_protocol::{
    frontier::ground::{INLINE_LIMIT, MAX_ITEMS, MAX_PAGES, MAX_REMOVED, PAGE_SIZE},
    ItemInstance, CROWBAR, FIELD_SUPPLIES,
};

mod frames;
mod pages;
mod view;

const ME: Recipient = Recipient {
    connection: 7,
    player_id: i32::MAX as u32,
};
const OTHER: Recipient = Recipient { player_id: 1, ..ME };
const RECONNECT: Recipient = Recipient {
    connection: 8,
    ..ME
};
const TICK: u64 = 1 << 34;
const LARGE: usize = INLINE_LIMIT + 1;

fn rows(n: usize) -> Vec<GroundItem3d> {
    (0..n)
        .map(|i| GroundItem3d {
            id: u32::MAX - i as u32,
            position: [0.0, 22.5, -3.25],
            item_id: FIELD_SUPPLIES.into(),
            instance: None,
        })
        .collect()
}

fn tool(row: &mut GroundItem3d, uuid: [u8; 16]) {
    row.item_id = CROWBAR.into();
    row.instance = Some(ItemInstance {
        uuid,
        durability: 60,
    });
}

fn page(source: &[GroundItem3d], offset: usize) -> GroundPage {
    GroundPage::from_slice(ME.player_id, TICK, source, offset).unwrap()
}

fn paged(total: usize) -> GroundUpdate {
    GroundUpdate::Paged { total }
}

fn delta(base_tick: u64, before: usize, removed: &[u32]) -> GroundUpdate {
    GroundUpdate::Delta {
        base_tick,
        before,
        removed: removed.to_vec(),
    }
}

fn cache() -> GroundCache {
    GroundCache::new(ME).unwrap()
}

fn baseline(source: &[GroundItem3d], items: &ItemRegistry) -> GroundCache {
    let mut ground = cache();
    if source.len() > INLINE_LIMIT {
        for start in (0..source.len()).step_by(PAGE_SIZE) {
            ground.stage(ME, page(source, start), items).unwrap();
        }
        ground
            .prepare(ME, TICK, &paged(source.len()), vec![], items)
            .unwrap()
            .adopt();
    } else {
        ground
            .prepare(ME, TICK, &GroundUpdate::Inline, source.to_vec(), items)
            .unwrap()
            .adopt();
    }
    published(&ground, TICK, TICK, source);
    ground
}

fn published(ground: &GroundCache, tick: u64, changed: u64, source: &[GroundItem3d]) {
    assert_eq!(
        ground.state(),
        Some(GroundState {
            player_id: ME.player_id,
            tick,
            total: source.len()
        })
    );
    assert_eq!(ground.changed_at(), Some(changed));
    assert_eq!(ground.rows(), source);
}

fn hidden(ground: &GroundCache) {
    assert!(ground.rows().is_empty());
    assert_eq!(ground.state(), None);
    assert_eq!(ground.changed_at(), None);
}
