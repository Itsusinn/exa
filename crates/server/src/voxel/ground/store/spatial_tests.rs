//! Compare the local queries with the authoritative ordered list.
use super::*;
use exa_protocol::{frontier::ground::INLINE_LIMIT, InventoryEntry, FIELD_SUPPLIES};
use exa_simulation::{distance, equipment::Footprint};

fn item(id: u32, position: [f32; 3]) -> GroundItem3d {
    GroundItem3d {
        instance: None,
        id,
        position,
        item_id: FIELD_SUPPLIES.into(),
    }
}

fn scattered(n: usize) -> Vec<GroundItem3d> {
    (0..n)
        .map(|i| {
            let x = (i * 37 % 257) as f32 - 128.;
            let y = (i * 17 % 16) as f32 + 1.;
            let z = (i * 113 % 509) as f32 - 254.;
            item((n - i) as u32, [x + 0.25, y, z + 0.75])
        })
        .collect()
}

#[test]
fn first_reachable_keeps_source_order_across_negative_bucket_seams_and_rejections() {
    let mut items = vec![
        item(90_000, [2., 4., 0.]),
        item(80_000, [1., 4.2, 0.5]),
        item(70_000, [0.8, 4.2, 0.5]),
        item(60_000, [-0.1, 3.9, -0.1]),
    ];
    items.extend(scattered(INLINE_LIMIT));
    let mut store = GroundStore::with_items(items);
    let center = [0., 4., 0.];
    let reachable = |p| distance(center, p) < 2. && p[0] != 1.;
    assert_eq!(store.first_near(center, 2, reachable), Some(2));
    let mut bag = PlayerInventory::default();
    bag.slots.fill(Some(InventoryEntry {
        item_id: FIELD_SUPPLIES.into(),
        quantity: 64,
        instance: None,
    }));
    assert!(store.pickup(&mut bag, 2, 64).unwrap().is_none());
    assert_eq!(store.first_near(center, 2, reachable), Some(2));
    bag.slots[0] = None;
    bag.revision = i64::MAX as u64;
    assert!(store.pickup(&mut bag, 2, 64).is_err());
    assert!(store.removed().is_empty());
    assert_eq!(store.first_near(center, 2, reachable), Some(2));
    bag.revision = 0;
    assert_eq!(store.pickup(&mut bag, 2, 64).unwrap().unwrap().id, 70_000);
    assert_eq!(store.first_near(center, 2, reachable), Some(2));
    assert_eq!(store.pickup(&mut bag, 2, 64).unwrap().unwrap().id, 60_000);
    assert_eq!(store.removed(), [70_000, 60_000]);
    assert_eq!(store.first_near(center, 2, reachable), None);
    store.begin_step();
    assert!(store.removed().is_empty());
    assert!(!store.occupies(Footprint::cell([-1, 3, -1])));
}

#[test]
fn local_queries_match_full_scans_through_removals_and_inline_transition() {
    let mut store = GroundStore::with_items(scattered(INLINE_LIMIT + 64));
    let mut bag = PlayerInventory::default();
    for step in 0..=65 {
        let index = (step * 1237) % store.items.len();
        let at = store.items[index].position;
        for offset in [-2., -1.99, 0., 1.99, 2.] {
            let pos = [at[0] + offset, at[1], at[2]];
            let reachable = |p| distance(pos, p) < 2.;
            let expected = store.items.iter().position(|item| reachable(item.position));
            assert_eq!(store.first_near(pos, 2, reachable), expected);
            let volume = Footprint::cell(pos.map(|v| v.floor() as i32)).with_border();
            let occupied = store
                .items
                .iter()
                .any(|item| volume.contains(item.position.map(|v| v.floor() as i32)));
            assert_eq!(store.occupies(volume), occupied);
        }
        let id = store.items[index].id;
        assert_eq!(store.pickup(&mut bag, index, 64).unwrap().unwrap().id, id);
        assert_eq!(store.removed(), [id]);
        store.begin_step();
    }
    assert!(store.cells.get().is_none());
    assert!(store.local_index().is_none());
    assert_eq!(bag.revision, 66);
}

#[test]
fn bulk_replacement_and_interrupted_restore_do_not_leave_stale_buckets() {
    let mut store = GroundStore::with_items(scattered(INLINE_LIMIT + 2));
    let point = [16.5, 32.5, -16.1];
    let cell = Footprint::cell([16, 32, -17]);
    assert!(!store.occupies(cell));
    assert!(store.occupies(Footprint::cell([0; 3]).expanded(u16::MAX)));
    assert!(!store.occupies(Footprint::cell([i32::MIN; 3]).expanded(u16::MAX)));
    let mut items = store.snapshot();
    items[0].position = point;
    store.replace_items(items);
    assert!(store.occupies(cell));
    let changed = store.restore_instances(|entry| {
        entry.position = [8., 8., 8.];
        Err("restore stopped")
    });
    assert_eq!(changed, Err("restore stopped"));
    assert!(!store.occupies(cell));
    assert!(store.occupies(Footprint::cell([8, 8, 8])));
    store.items_for_test_mut()[0].position = point;
    assert!(store.occupies(cell));
    store.restore_instances(|_| Ok::<_, ()>(())).unwrap();
    assert!(store.cells.get().is_some());
}

#[test]
fn distant_items_do_not_reach_pickup_visibility_checks() {
    use std::cell::Cell;

    let mut items = scattered(10_000);
    items.push(item(20_000, [0.25, 67., -0.25]));
    let store = GroundStore::with_items(items);
    let queries = Cell::new(0);
    let found = store.first_near([0., 67., 0.], 2, |_| {
        queries.set(queries.get() + 1);
        false
    });
    assert_eq!(found, None);
    assert_eq!(queries.get(), 1);
}
