use super::*;
use crate::{
    frontier::{ground::INLINE_LIMIT, notices::Notices},
    messages::V36Message,
    InventoryEntry, FIELD_SUPPLIES,
};
use rmp_serde::{from_slice, to_vec};

fn sample() -> WorldFrame {
    WorldFrame {
        snapshot: Snapshot3d {
            survival: None,
            seq: 123,
            body: Body::default(),
            flying: true,
            actors: vec![],
            items: vec![],
            hp: 100,
            inventory: Default::default(),
            log: vec![],
            container: None,
            container_error: String::new(),
        },
        frontier: FrontierSnapshot {
            tick: 9,
            clock: Default::default(),
            scene: Default::default(),
            notices: Notices::new(vec![]).unwrap(),
            private: None,
        },
        ground: GroundUpdate::Inline,
    }
}

fn item(id: u32) -> GroundItem3d {
    GroundItem3d {
        id,
        position: [8.5, 24., 8.5],
        item_id: FIELD_SUPPLIES.into(),
        instance: None,
    }
}

// Bypass the new writer, including its bound on the historical items field.
fn raw(w: &WorldFrame) -> Vec<u8> {
    to_vec(&(&w.snapshot, &w.frontier, &w.ground)).unwrap()
}

fn reject(w: &WorldFrame) {
    let mut tagged = b"\x81\xa7World3d".to_vec();
    tagged.extend(raw(w));
    assert!(from_slice::<crate::ServerMessage>(&tagged).is_err());
    assert!(to_vec(&crate::ServerMessage::World3d(Box::new(w.clone()))).is_err());
    assert!(to_vec(w).is_err());
    assert!(from_slice::<WorldFrame>(&raw(w)).is_err());
}

#[test]
fn capture_style_sandbox_stream_keeps_the_old_snapshot_and_next_boundary() {
    use std::io::Cursor;
    let old = V36Message::World3d(sample().snapshot);
    let next = V36Message::ClockSync {
        mode: crate::GameMode::Sandbox,
        clock: Default::default(),
    };
    let mut bytes = to_vec(&old).unwrap();
    assert!(from_slice::<crate::ServerMessage>(&bytes).is_err());
    let boundary = bytes.len();
    bytes.extend(to_vec(&next).unwrap());
    let mut stream = Cursor::new(&bytes);
    let first: V36Message = rmp_serde::from_read(&mut stream).unwrap();
    assert_eq!(first, old);
    assert_eq!(stream.position() as usize, boundary);
    let second: V36Message = rmp_serde::from_read(&mut stream).unwrap();
    assert_eq!(second, next);
    assert_eq!(stream.position() as usize, bytes.len());
}

#[test]
fn compact_snapshot_preserves_container_and_all_eleven_slots() {
    let mut w = sample();
    w.snapshot.container = Some(Box::new(ContainerSnapshot {
        position: [-8, 24, 7],
        revision: u64::MAX,
        items: vec![InventoryEntry {
            item_id: FIELD_SUPPLIES.into(),
            quantity: 2,
            instance: None,
        }],
    }));
    w.snapshot.container_error = "已变化".into();
    w.snapshot.items.push(item(13));
    let bytes = to_vec(&w).unwrap();
    assert_eq!(&bytes[..2], &[0x93, 0x9b]);
    assert_eq!(bytes, raw(&w));
    assert_eq!(from_slice::<WorldFrame>(&bytes).unwrap(), w);
}

#[test]
fn required_arrays_reject_wrong_lengths_types_and_missing_parts() {
    let w = sample();
    let bytes = raw(&w);
    assert_eq!(from_slice::<WorldFrame>(&bytes).unwrap(), w);
    for end in 0..bytes.len() {
        assert!(from_slice::<WorldFrame>(&bytes[..end]).is_err());
    }
    for (index, marker) in [(0, 0x92), (0, 0x94), (1, 0x9a), (1, 0x9c)] {
        let mut bad = bytes.clone();
        bad[index] = marker;
        assert!(from_slice::<WorldFrame>(&bad).is_err());
    }
    for bad in [
        to_vec(&(&w.snapshot, &w.frontier)).unwrap(),
        to_vec(&(&w.snapshot, &w.ground, &w.frontier)).unwrap(),
        to_vec(&(&w.snapshot, &w.frontier, ())).unwrap(),
        to_vec(&((), &w.frontier, &w.ground)).unwrap(),
        to_vec(&(&w.snapshot, (), &w.ground)).unwrap(),
        rmp_serde::to_vec_named(&(&w.snapshot, &w.frontier, &w.ground)).unwrap(),
    ] {
        assert!(from_slice::<WorldFrame>(&bad).is_err());
    }
}

#[test]
fn only_wrapped_snapshot_rejects_oversized_or_invalid_inline_rows() {
    let mut w = sample();
    w.snapshot.items = (0..=INLINE_LIMIT as u32).map(item).collect();
    reject(&w);
    let old = V36Message::World3d(w.snapshot);
    assert_eq!(
        from_slice::<V36Message>(&to_vec(&old).unwrap()).unwrap(),
        old
    );

    let mut w = sample();
    w.snapshot.items = vec![item(1), item(1)];
    reject(&w);
    w.snapshot.items[1] = item(2);
    w.snapshot.items[1].item_id.clear();
    reject(&w);
}

#[test]
fn forged_inline_array32_is_rejected_before_any_row() {
    let w = sample();
    let s = &w.snapshot;
    let prefix = to_vec(&(&s.survival, s.seq, s.body, s.flying, &s.actors)).unwrap();
    let bytes = raw(&w);
    let offset = 1 + prefix.len();
    assert_eq!(&bytes[2..offset], &prefix[1..]);
    assert_eq!(bytes[offset], 0x90);
    for marker in [0xc0, 0x80, 0xc3] {
        let mut bad = bytes.clone();
        bad[offset] = marker;
        assert!(from_slice::<WorldFrame>(&bad).is_err());
    }
    for count in [INLINE_LIMIT as u32 + 1, u32::MAX] {
        let mut bad = bytes[..offset].to_vec();
        bad.push(0xdd);
        bad.extend(count.to_be_bytes());
        let err = from_slice::<WorldFrame>(&bad).unwrap_err();
        assert!(
            err.to_string()
                .contains(&format!("at most {INLINE_LIMIT} public rows")),
            "{err}"
        );
    }
}

#[test]
fn ground_source_and_delta_tick_are_bound_in_both_directions() {
    let mut w = sample();
    let total = INLINE_LIMIT + 1;
    w.snapshot.items.push(item(1));
    w.ground = GroundUpdate::Paged { total };
    reject(&w);
    let delta = |base_tick| GroundUpdate::Delta {
        base_tick,
        before: total,
        removed: vec![],
    };
    w.ground = delta(8);
    reject(&w);
    w.snapshot.items.clear();
    assert_eq!(from_slice::<WorldFrame>(&to_vec(&w).unwrap()).unwrap(), w);
    for base in [7, 9, 10] {
        w.ground = delta(base);
        reject(&w);
    }
    w.frontier.tick = i64::MAX as u64;
    w.ground = delta(w.frontier.tick - 1);
    assert_eq!(from_slice::<WorldFrame>(&to_vec(&w).unwrap()).unwrap(), w);
    w.ground = delta(u64::MAX);
    assert!(to_vec(&w).is_err());
    w.ground = GroundUpdate::Inline;
    w.frontier.tick = 0;
    reject(&w);
    w.frontier.tick = 1;
    w.frontier.clock.advance_tick();
    assert_eq!(from_slice::<WorldFrame>(&to_vec(&w).unwrap()).unwrap(), w);
    w.frontier.clock.advance_tick();
    reject(&w);
}
