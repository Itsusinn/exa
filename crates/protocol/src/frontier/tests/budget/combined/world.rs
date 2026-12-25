//! Complete v37 bodies using the production ServerMessage codec.
//! These dense projections measure specific legal inputs, not an upper bound
//! for every inventory, variable-length string or reachable world.

use super::{
    catalog, frame, from_slice, ground, recipient, to_vec, GameMode, GroundItem3d, ItemRegistry,
    V36Message, View, MAX_BODY, MAX_ITEM_KEY,
};
use crate::frontier::{
    ground::{
        Error, GroundPage, GroundState, GroundUpdate, INLINE_LIMIT, MAX_ITEMS, MAX_PAGES,
        MAX_REMOVED, PAGE_SIZE,
    },
    world::WorldFrame,
};
use crate::ServerMessage;

mod validation;

fn world(view: View) -> (u32, WorldFrame) {
    let (id, message, frontier) = recipient(view);
    let V36Message::World3d(snapshot) = message else {
        panic!("expected world")
    };
    (
        id,
        WorldFrame {
            snapshot,
            frontier,
            ground: GroundUpdate::Inline,
        },
    )
}

fn legacy_rows(total: usize) -> Vec<GroundItem3d> {
    let key = format!("legacy:{}", "x".repeat(128));
    assert_eq!(key.len(), MAX_ITEM_KEY);
    assert!(ItemRegistry::valid_saved_id(&key));
    (0..total)
        .map(|i| GroundItem3d {
            item_id: key.clone(),
            ..ground(i)
        })
        .collect()
}

fn roundtrip(message: ServerMessage, tag: &[u8], payload: &[u8]) -> (ServerMessage, usize) {
    let bytes = to_vec(&message).unwrap();
    let size = bytes.len();
    assert_eq!(MAX_BODY, 1_048_576);
    assert!(size <= MAX_BODY, "{tag:?} body={size} limit={MAX_BODY}");
    assert_eq!(size, tag.len() + payload.len());
    assert_eq!(&bytes[..tag.len()], tag);
    assert_eq!(&bytes[tag.len()..], payload);
    let (header, body) = frame::encode(&bytes).unwrap();
    assert_eq!(header.len(), 4);
    assert_eq!(u32::from_be_bytes(header) as usize, size);
    assert_eq!(body, bytes.as_slice());
    let received = frame::decode(&header).unwrap().finish(bytes).unwrap();
    let decoded = from_slice::<ServerMessage>(&received).unwrap();
    assert_eq!(decoded, message);
    (decoded, size)
}

fn measure_world(
    view: View,
    id: u32,
    items: &ItemRegistry,
    w: WorldFrame,
    staged: Option<GroundState>,
    previous: Option<GroundState>,
    total: usize,
) -> usize {
    let tick = w.frontier.tick;
    let check = |w: &WorldFrame| {
        w.frontier
            .validate_for(GameMode::Survival, id, &w.snapshot, items)
            .unwrap();
        assert_eq!(
            w.ground.validate_for(
                id,
                w.frontier.tick,
                &w.snapshot.items,
                staged,
                previous,
                items
            ),
            Ok(GroundState {
                player_id: id,
                tick,
                total
            })
        );
    };
    check(&w);

    let f = &w.frontier;
    let scene = to_vec(&f.scene).unwrap().len();
    let notices = to_vec(&f.notices).unwrap().len();
    let private = to_vec(&f.private).unwrap().len();
    let times = to_vec(&f.tick).unwrap().len() + to_vec(&f.clock).unwrap().len();
    let frontier = to_vec(f).unwrap().len();
    assert_eq!(frontier, 1 + times + scene + notices + private);
    let snapshot = to_vec(&w.snapshot).unwrap().len();
    let inline = to_vec(&w.snapshot.items).unwrap().len();
    let update = to_vec(&w.ground).unwrap().len();
    // Independent encoding uses the original Snapshot3d, including items.
    let payload = to_vec(&(&w.snapshot, f, &w.ground)).unwrap();
    assert_eq!(payload[0], 0x93);
    assert_eq!(payload.len(), 1 + snapshot + frontier + update);
    let tag = b"\x81\xa7World3d";
    let (decoded, size) = roundtrip(ServerMessage::World3d(Box::new(w)), tag, &payload);
    let ServerMessage::World3d(received) = decoded else {
        panic!("expected world")
    };
    check(&received);
    assert_eq!(received.snapshot.seq, u32::MAX);
    assert_eq!(received.frontier.tick, (1 << 53) + 124);
    // Pin both projections independently of the component sum.
    let expected = match (&received.ground, total, inline) {
        (GroundUpdate::Inline, 1024, 43_011) => 572_487,
        (GroundUpdate::Inline, 1024, 163_843) => 693_319,
        (GroundUpdate::Paged { .. }, 1025 | 4096, 1) => 529_480,
        (GroundUpdate::Paged { .. }, 100_000, 1) => 529_482,
        (GroundUpdate::Delta { .. }, 100_000, 1) => 529_493,
        (GroundUpdate::Delta { .. }, 99_984, 1) => 529_575,
        _ => panic!("unexpected world sample"),
    };
    let extra = match view {
        View::Driving => 0,
        View::Cargo => 471,
    };
    assert_eq!(size, expected + extra);
    println!(
        "{view:?} tick={tick} total={total} {:?} snapshot={snapshot} inline_in_snapshot={inline} times={times} scene={scene} notices={notices} private={private} frontier={frontier} update={update} array=1 tag={} body={size} remaining={} header=4",
        received.ground, tag.len(), MAX_BODY - size
    );
    size
}

#[test]
fn full_inline_supplies_and_longest_saved_keys_fit_both_views() {
    let items = catalog::catalog();
    assert_eq!(INLINE_LIMIT, 1024);
    for view in [View::Driving, View::Cargo] {
        for rows in [
            (0..INLINE_LIMIT).map(ground).collect(),
            legacy_rows(INLINE_LIMIT),
        ] {
            let (id, mut w) = world(view);
            let row = to_vec(&rows[0]).unwrap().len();
            assert_eq!(
                row,
                if rows[0].item_id.len() == MAX_ITEM_KEY {
                    160
                } else {
                    42
                }
            );
            assert_eq!(to_vec(&rows).unwrap().len(), 3 + INLINE_LIMIT * row);
            w.snapshot.items = rows;
            measure_world(view, id, &items, w, None, None, INLINE_LIMIT);
        }
    }
}

fn pages(source: &[GroundItem3d], expected: GroundState, items: &ItemRegistry) -> usize {
    let mut received = 0;
    let mut count = 0;
    let mut bytes = 0;
    let mut ids = std::collections::HashSet::new();
    let tag = b"\x81\xaaGroundPage";
    for offset in (0..source.len()).step_by(PAGE_SIZE) {
        let page =
            GroundPage::from_slice(expected.player_id, expected.tick, source, offset).unwrap();
        page.validate_for(expected, offset, items).unwrap();
        let payload = to_vec(&page).unwrap();
        let (decoded, size) = roundtrip(ServerMessage::GroundPage(page), tag, &payload);
        let ServerMessage::GroundPage(page) = decoded else {
            panic!("expected page")
        };
        page.validate_for(expected, received, items).unwrap();
        let expected_size = match (expected.total, count) {
            (1025, 0) => 164_034,
            (4096, 0) => 655_394,
            (100_000, 0) => 655_396,
            (100_000, 1..=15) => 655_398,
            (100_000, 16..=23) => 655_400,
            (100_000, 24) => 271_400,
            _ => panic!("unexpected page sample"),
        };
        assert_eq!(size, expected_size);
        let n = page.rows().len();
        let rows = to_vec(page.rows()).unwrap().len();
        assert_eq!(rows, 3 + 160 * n);
        assert_eq!(n, PAGE_SIZE.min(expected.total - received));
        assert_eq!(page.rows(), &source[received..received + n]);
        assert!(page.rows().iter().all(|row| ids.insert(row.id)));
        println!(
            "page={count} tick={} offset={offset} count={n} rows={rows} metadata={} payload={} tag={} body={size} remaining={} header=4",
            expected.tick, payload.len() - rows, payload.len(), tag.len(), MAX_BODY - size
        );
        received += n;
        bytes += size;
        count += 1;
    }
    assert_eq!(received, expected.total);
    assert_eq!(ids.len(), expected.total);
    assert_eq!(count, if received == MAX_ITEMS { 25 } else { 1 });
    println!(
        "total={received} pages={count} page_bodies={bytes} page_headers={}",
        4 * count
    );
    bytes
}

#[test]
fn complete_first_baselines_and_same_tick_control_fit_both_views() {
    let items = catalog::catalog();
    assert_eq!((PAGE_SIZE, MAX_ITEMS, MAX_PAGES), (4096, 100_000, 25));
    assert_eq!(MAX_ITEMS % PAGE_SIZE, 1696);
    let all = legacy_rows(MAX_ITEMS);
    for view in [View::Driving, View::Cargo] {
        for total in [1025, PAGE_SIZE, MAX_ITEMS] {
            let (id, mut w) = world(view);
            let staged = GroundState {
                player_id: id,
                tick: w.frontier.tick,
                total,
            };
            let bytes = pages(&all[..total], staged, &items);
            w.ground = GroundUpdate::Paged { total };
            let control = measure_world(view, id, &items, w, Some(staged), None, total);
            println!(
                "{view:?} total={total} pages_plus_control={} including_headers={}",
                bytes + control,
                bytes + control + 4 * (total.div_ceil(PAGE_SIZE) + 1)
            );
        }
    }
}

#[test]
fn zero_and_sixteen_actual_removals_fit_both_views() {
    let items = catalog::catalog();
    assert_eq!(MAX_REMOVED, 16);
    let all = legacy_rows(MAX_ITEMS);
    for view in [View::Driving, View::Cargo] {
        for n in [0, MAX_REMOVED] {
            let (id, mut w) = world(view);
            let previous = GroundState {
                player_id: id,
                tick: w.frontier.tick - 1,
                total: all.len(),
            };
            w.ground = GroundUpdate::Delta {
                base_tick: previous.tick,
                before: previous.total,
                removed: all.iter().rev().take(n).map(|row| row.id).collect(),
            };
            assert_eq!(
                to_vec(&w.ground).unwrap().len(),
                if n == 0 { 23 } else { 105 }
            );
            measure_world(view, id, &items, w, None, Some(previous), all.len() - n);
        }
    }
}
