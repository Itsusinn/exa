use super::*;
use crate::{
    frontier::{
        frame::Error as FrameError,
        private::{self, Selection},
    },
    ItemInstance, CROWBAR,
};
use std::io::Cursor;

#[test]
fn historical_world_and_new_envelope_cannot_decode_one_another() {
    let (_, mut w) = world(View::Cargo);
    w.snapshot.items = legacy_rows(INLINE_LIMIT);
    let old = V36Message::World3d(w.snapshot);
    let bytes = to_vec(&old).unwrap();
    assert!(bytes.starts_with(b"\x81\xa7World3d\x9b"));
    // Historical capture cursors read one value at a time from a stream.
    let mut stream = Cursor::new(bytes.as_slice());
    let decoded: V36Message = rmp_serde::from_read(&mut stream).unwrap();
    assert_eq!(stream.position() as usize, bytes.len());
    assert_eq!(decoded, old);
    assert!(from_slice::<ServerMessage>(&bytes).is_err());

    assert!(rmp_serde::from_read::<_, ServerMessage>(Cursor::new(bytes)).is_err());
    let V36Message::World3d(snapshot) = decoded else {
        panic!("expected old world")
    };
    w.snapshot = snapshot;
    let new = ServerMessage::World3d(Box::new(w));
    let bytes = to_vec(&new).unwrap();
    assert!(bytes.starts_with(b"\x81\xa7World3d\x93\x9b"));
    assert_eq!(from_slice::<ServerMessage>(&bytes).unwrap(), new);
    assert!(from_slice::<V36Message>(&bytes).is_err());
    assert!(rmp_serde::from_read::<_, V36Message>(Cursor::new(bytes)).is_err());
}

#[test]
fn nested_clock_mismatch_rejected_inside_tagged_message() {
    let (_, mut w) = world(View::Driving);
    // Alone the notices and the private projection are valid. The new clock
    // is still below the simulation tick but no longer matches their time.
    w.frontier.clock.advance_tick();
    let f = &w.frontier;
    let raw = (f.tick, f.clock, &f.scene, &f.notices, &f.private);
    let mut bytes = b"\x81\xa7World3d".to_vec();
    bytes.extend(to_vec(&(&w.snapshot, raw, &w.ground)).unwrap());
    assert!(from_slice::<ServerMessage>(&bytes).is_err());
    assert!(to_vec(&ServerMessage::World3d(Box::new(w))).is_err());
}

fn structural_roundtrip(w: WorldFrame) -> WorldFrame {
    let message = ServerMessage::World3d(Box::new(w));
    let ServerMessage::World3d(decoded) = from_slice(&to_vec(&message).unwrap()).unwrap() else {
        panic!("expected world")
    };
    *decoded
}

#[test]
fn structure_does_not_authorize_owner_cargo_or_ground_tools() {
    let items = catalog::catalog();
    let (id, mut w) = world(View::Cargo);
    w.snapshot.items.push(GroundItem3d {
        item_id: CROWBAR.into(),
        instance: Some(ItemInstance {
            uuid: [31; 16],
            durability: 60,
        }),
        ..ground(0)
    });
    let mut w = structural_roundtrip(w);
    let check = |w: &WorldFrame, player| {
        w.frontier
            .validate_for(GameMode::Survival, player, &w.snapshot, &items)
    };
    let inline = |w: &WorldFrame| {
        w.ground
            .validate_for(id, w.frontier.tick, &w.snapshot.items, None, None, &items)
    };
    check(&w, id).unwrap();
    assert_eq!(inline(&w).unwrap().total, 1);
    assert_eq!(check(&w, id - 1), Err(FrameError::MissingActor));
    w.snapshot.items[0].instance.as_mut().unwrap().durability = 61;
    let mut w = structural_roundtrip(w);
    check(&w, id).unwrap();
    assert_eq!(inline(&w), Err(Error::Instance));

    w.snapshot.items.clear();
    let Some(Selection::Vehicle(cargo)) = &mut w.frontier.private.as_mut().unwrap().selection
    else {
        panic!("expected cargo")
    };
    let tool = cargo.slots.as_mut().unwrap()[8].as_mut().unwrap();
    tool.instance.as_mut().unwrap().durability = 61;
    let w = structural_roundtrip(w);
    assert_eq!(inline(&w).unwrap().total, 0);
    assert_eq!(
        check(&w, id),
        Err(FrameError::Private(private::Error::Cargo))
    );
}

#[test]
fn valid_control_still_requires_complete_matching_stage_or_previous_state() {
    let items = catalog::catalog();
    let (id, mut w) = world(View::Driving);
    let total = INLINE_LIMIT + 1;
    let tick = w.frontier.tick;
    let state = GroundState {
        player_id: id,
        tick,
        total,
    };
    let past = GroundState {
        tick: tick - 1,
        ..state
    };
    let check = |w: &WorldFrame, staged, previous| {
        w.ground.validate_for(
            id,
            w.frontier.tick,
            &w.snapshot.items,
            staged,
            previous,
            &items,
        )
    };
    w.ground = GroundUpdate::Paged { total };
    let mut w = structural_roundtrip(w);
    assert_eq!(check(&w, None, None), Err(Error::Staging));
    assert_eq!(check(&w, Some(past), None), Err(Error::Staging));
    assert_eq!(check(&w, Some(state), None), Ok(state));
    w.ground = GroundUpdate::Delta {
        base_tick: past.tick,
        before: total,
        removed: vec![],
    };
    let w = structural_roundtrip(w);
    assert_eq!(check(&w, None, None), Err(Error::Previous));
    assert_eq!(check(&w, None, Some(state)), Err(Error::Previous));
    assert_eq!(check(&w, Some(state), Some(past)), Err(Error::Staging));
    assert_eq!(check(&w, None, Some(past)), Ok(state));
}

#[test]
fn tagged_pages_require_the_right_recipient_tick_and_offset() {
    let items = catalog::catalog();
    let source = legacy_rows(PAGE_SIZE + 1);
    let last = GroundPage::from_slice(8, 72, &source, PAGE_SIZE).unwrap();
    let expected = last.state;
    let bytes = to_vec(&ServerMessage::GroundPage(last)).unwrap();
    assert!(from_slice::<V36Message>(&bytes).is_err());
    assert!(from_slice::<ServerMessage>(&bytes[..bytes.len() - 1]).is_err());
    let ServerMessage::GroundPage(page) = from_slice(&bytes).unwrap() else {
        panic!("expected page")
    };
    let check = |state, offset| page.validate_for(state, offset, &items);
    assert_eq!(check(expected, PAGE_SIZE), Ok(()));
    assert_eq!(check(expected, 0), Err(Error::Offset));
    assert_eq!(
        check(
            GroundState {
                tick: 73,
                ..expected
            },
            PAGE_SIZE
        ),
        Err(Error::Tick)
    );
    assert_eq!(
        check(
            GroundState {
                player_id: 7,
                ..expected
            },
            PAGE_SIZE
        ),
        Err(Error::PlayerId)
    );
    assert_eq!(
        check(
            GroundState {
                total: PAGE_SIZE + 2,
                ..expected
            },
            PAGE_SIZE
        ),
        Err(Error::Total)
    );
    let mut forged = b"\x81\xaaGroundPage".to_vec();
    forged.extend(to_vec(&(8, 72, source.len(), 0, page.rows())).unwrap());
    assert!(from_slice::<ServerMessage>(&forged).is_err());
}

#[test]
fn world_preserves_independent_input_and_private_request_sequences() {
    let (id, mut w) = world(View::Cargo);
    let request = private::PageRequest {
        player_id: id,
        generation: w.snapshot.survival.as_ref().unwrap().life.generation,
        request_id: (1 << 53) + 123,
        after: None,
    };
    w.frontier.private.as_mut().unwrap().tracking.request_id = request.request_id;
    let tick = w.frontier.tick;
    w.snapshot.seq = 0;
    let w = structural_roundtrip(w);
    w.frontier
        .validate_for(GameMode::Survival, id, &w.snapshot, &catalog::catalog())
        .unwrap();
    assert_eq!((w.snapshot.seq, w.frontier.tick), (0, tick));
    let view = w.frontier.private.as_ref().unwrap();
    assert!(view.echoes(&request));
    for other in [
        private::PageRequest {
            player_id: id - 1,
            ..request
        },
        private::PageRequest {
            generation: 1,
            ..request
        },
        private::PageRequest {
            request_id: request.request_id - 1,
            ..request
        },
        private::PageRequest {
            after: Some(0),
            ..request
        },
    ] {
        assert!(!view.echoes(&other));
    }
    let receipt = view.receipt.as_ref().unwrap();
    assert_eq!((receipt.request_id, receipt.success), (99, false));
    let result = view.vehicle_result.as_ref().unwrap();
    assert_eq!((result.request_id, result.success), (3, true));
}
