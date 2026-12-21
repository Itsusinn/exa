//! Compact MessagePack budget before the Snapshot3d integration. Each pair
//! is ONE synthetic body. Neither a protocol version nor a worst-case bound.

use super::{sample, ServerMessage, Snapshot3d, MAX_BODY};
use crate::{
    frontier::frame::FrontierSnapshot, valid_position, GameMode, GroundItem3d, ItemRegistry,
    FIELD_SUPPLIES, MAX_ITEM_KEY,
};
use exa_codec::frame;
use fixture::{recipient, View};
use rmp_serde::{from_slice, to_vec};

mod catalog;
mod fixture;
mod world;

const SAVED_ITEMS: usize = 100_000;
const MODERATE: usize = 1024;

#[derive(Clone, Copy, Debug)]
struct Sizes {
    original: usize,
    combined: usize,
}

fn check_body(bytes: &[u8]) {
    match frame::encode(bytes) {
        Some((prefix, payload)) => {
            assert!(bytes.len() <= MAX_BODY);
            assert_eq!(u32::from_be_bytes(prefix) as usize, bytes.len());
            assert_eq!(payload, bytes);
        }
        None => assert!(bytes.len() > MAX_BODY),
    }
}

// The only temporary wrapper. Once Snapshot3d carries the frontier, encode
// and decode a single ServerMessage here, replace the fixarray(2) accounting
// with the actual field/header delta and keep the v36 baseline, frame checks,
// decoded equality, validate_for and ground-item boundary assertions.
fn temporary_body(
    message: &ServerMessage,
    frontier: &FrontierSnapshot,
    original: &[u8],
    extra: &[u8],
) -> (usize, Snapshot3d, FrontierSnapshot) {
    let pair = to_vec(&(message, frontier)).unwrap();
    assert_eq!(pair.len(), 1 + original.len() + extra.len());
    assert_eq!(pair[0], 0x92);
    assert_eq!(&pair[1..1 + original.len()], original);
    assert_eq!(&pair[1 + original.len()..], extra);
    check_body(&pair);

    // Rejected bodies are decoded only as raw MessagePack in this test.
    let (decoded, received): (ServerMessage, FrontierSnapshot) = from_slice(&pair).unwrap();
    assert_eq!(&decoded, message);
    assert_eq!(&received, frontier);
    let ServerMessage::World3d(snapshot) = decoded else {
        panic!("expected decoded world")
    };
    (pair.len(), snapshot, received)
}

fn measure(
    id: u32,
    message: &ServerMessage,
    frontier: &FrontierSnapshot,
    items: &ItemRegistry,
) -> Sizes {
    let ServerMessage::World3d(world) = message else {
        panic!("expected world")
    };
    frontier
        .validate_for(GameMode::Survival, id, world, items)
        .unwrap();
    let original = to_vec(message).unwrap();
    let extra = to_vec(frontier).unwrap();
    let scene = to_vec(&frontier.scene).unwrap().len();
    let notices = to_vec(&frontier.notices).unwrap().len();
    let private = to_vec(&frontier.private).unwrap().len();
    let times = to_vec(&frontier.tick).unwrap().len() + to_vec(&frontier.clock).unwrap().len();
    assert_eq!(extra.len(), 1 + times + scene + notices + private);

    check_body(&original);
    assert_eq!(&from_slice::<ServerMessage>(&original).unwrap(), message);
    let (combined, snapshot, received) = temporary_body(message, frontier, &original, &extra);
    received
        .validate_for(GameMode::Survival, id, &snapshot, items)
        .unwrap();

    let sizes = Sizes {
        original: original.len(),
        combined,
    };
    let remaining = |n: usize| MAX_BODY as i64 - n as i64;
    println!(
        "ground={} cargo={} world={} world_remaining={} scene={scene} notices={notices} private={private} times={times} frontier={} pair={} pair_remaining={} limit={MAX_BODY}",
        world.items.len(), frontier.private.as_ref().unwrap().selection.is_some(),
        sizes.original, remaining(sizes.original), extra.len(), sizes.combined, remaining(sizes.combined),
    );
    sizes
}

// A stackable, non-instance entity. Collocated drops exercise one valid
// column without assuming anything about terrain, spawn or pickup rates.
fn ground(index: usize) -> GroundItem3d {
    assert!(index < SAVED_ITEMS);
    GroundItem3d {
        id: 0x7000_0000 + index as u32,
        position: [8.5, 24., 8.5],
        item_id: FIELD_SUPPLIES.into(),
        instance: None,
    }
}

fn row_bytes(items: &ItemRegistry) -> usize {
    let first = ground(0);
    assert!(valid_position(first.position));
    assert!(ItemRegistry::valid_saved_id(&first.item_id));
    assert!((1..=MAX_ITEM_KEY).contains(&first.item_id.len()));
    let definition = items.get(&first.item_id).unwrap();
    assert!(definition.stack_limit > 1 && definition.durability_max.is_none());
    // fixarray(4), uint32, fixarray(3) of f32, fixstr, nil.
    let bytes = to_vec(&first).unwrap().len();
    assert_eq!(bytes, 1 + 5 + (1 + 3 * 5) + (1 + FIELD_SUPPLIES.len()) + 1);
    assert_eq!(to_vec(&ground(SAVED_ITEMS - 1)).unwrap().len(), bytes);
    bytes
}

fn grow(message: &mut ServerMessage, count: usize) {
    let ServerMessage::World3d(world) = message else {
        panic!("expected world")
    };
    let start = world.items.len();
    assert!((start..=SAVED_ITEMS).contains(&count));
    world.items.extend((start..count).map(ground));
}

fn check_growth(empty: Sizes, measured: Sizes, count: usize, row: usize) {
    // The empty array already cost one byte in each baseline.
    let header_delta = match count {
        0..=15 => 0,
        16..=65_535 => 2,
        _ => 4,
    };
    let growth = count * row + header_delta;
    assert_eq!(measured.original, empty.original + growth);
    assert_eq!(measured.combined, empty.combined + growth);
}

#[test]
fn driver_and_parked_cargo_fit_until_the_combined_item_boundary() {
    let items = catalog::catalog();
    let row = row_bytes(&items);
    assert_eq!(MAX_BODY, 1_048_576);
    for view in [View::Driving, View::Cargo] {
        let (id, mut message, frontier) = recipient(view);
        let empty = measure(id, &message, &frontier, &items);
        assert!(empty.original < empty.combined && empty.combined + 2 <= MAX_BODY);
        // Both bodies replace fixarray(0) with array16. Check that both
        // adjacent pairs stay in that range and reuse the same growing Vec.
        let n = (MAX_BODY - empty.combined - 2) / row;
        let n36 = (MAX_BODY - empty.original - 2) / row;
        assert!((MODERATE + 1..65_535).contains(&n));
        assert!((n + 2..65_535).contains(&n36));
        println!(
            "{view:?} row={row} pair_last_fit={n} v36_last_fit={n36} v36_only={}..={n36}",
            n + 1
        );
        for count in [MODERATE, n, n + 1, n36, n36 + 1] {
            grow(&mut message, count);
            let measured = measure(id, &message, &frontier, &items);
            check_growth(empty, measured, count, row);
            if count <= n36 {
                assert!(measured.original <= MAX_BODY);
            } else {
                assert!(measured.original > MAX_BODY);
            }
            assert_eq!(measured.combined <= MAX_BODY, count <= n);
            if count == n {
                assert!(MAX_BODY - measured.combined < row);
            }
            if count == n36 {
                assert!(MAX_BODY - measured.original < row);
            }
        }
    }
}

#[test]
fn saved_item_limit_already_overflows_the_original_world() {
    let items = catalog::catalog();
    let (id, mut message, frontier) = recipient(View::Driving);
    let empty = measure(id, &message, &frontier, &items);
    grow(&mut message, SAVED_ITEMS);
    let full = measure(id, &message, &frontier, &items);
    check_growth(empty, full, SAVED_ITEMS, row_bytes(&items));
    assert!(full.original > MAX_BODY);
    assert!(full.combined > MAX_BODY);
}
