use crate::{
    community::{Action, PanelKey, Request},
    frontier::private::PageRequest,
    vehicle::{VehicleAction, VehicleOperation, VehicleRequest, VehicleTarget},
    ClientMessage, ITEM_STACK_LIMIT, PROTOCOL_VERSION,
};
use exa_codec::frame;
use rmp_serde::{from_slice, to_vec};

const MAX: u64 = i64::MAX as u64;
const PLAYER: u32 = i32::MAX as u32;
const VEHICLE: &[u8] = b"\x81\xa7Vehicle";
const COMMUNITY: &[u8] = b"\x81\xa9Community";
const TRACKING: &[u8] = b"\x81\xa8Tracking";

fn vehicle() -> VehicleRequest {
    VehicleRequest {
        player_id: PLAYER,
        generation: u32::MAX,
        request_id: MAX,
        yaw: 1.25,
        pitch: -0.5,
        action: VehicleAction::Operate {
            target: VehicleTarget {
                id: MAX,
                revision: MAX,
            },
            inventory_revision: MAX,
            operation: VehicleOperation::Withdraw {
                cargo_slot: 8,
                target: Some(35),
                quantity: ITEM_STACK_LIMIT,
            },
        },
    }
}

fn community() -> Request {
    Request {
        player_id: PLAYER,
        generation: u32::MAX,
        request_id: MAX,
        yaw: 1.25,
        pitch: -0.5,
        action: Action::Deliver {
            panel: PanelKey {
                id: 0x83ff_ffff,
                token: MAX,
                revision: MAX,
            },
            serial: MAX,
            expected_inventory_revision: MAX,
        },
    }
}

fn tracking() -> PageRequest {
    PageRequest {
        player_id: PLAYER,
        generation: u32::MAX,
        request_id: MAX,
        after: Some(u32::MAX),
    }
}

fn check(message: ClientMessage, tag: &[u8], payload: &[u8], size: usize) {
    let bytes = to_vec(&message).unwrap();
    assert_eq!(bytes, [tag, payload].concat());
    assert_eq!(bytes.len(), size);
    let (header, body) = frame::encode(&bytes).unwrap();
    assert_eq!(u32::from_be_bytes(header) as usize, size);
    assert_eq!(body, bytes.as_slice());
    let body = frame::decode(&header).unwrap().finish(bytes).unwrap();
    assert_eq!(from_slice::<ClientMessage>(&body).unwrap(), message);
    assert!(from_slice::<ClientMessage>(&body[..size - 1]).is_err());
    println!(
        "command={:?} body={size} header=4",
        std::str::from_utf8(&tag[2..]).unwrap()
    );
}

#[test]
fn full_width_commands_keep_three_independent_ids_and_exact_tags() {
    // A well-formed request for stale or exhausted facts must reach the
    // world. Only it can check the displayed quote, access and inventory.
    let v = vehicle();
    assert!(v.valid());
    check(ClientMessage::Vehicle(v), VEHICLE, &to_vec(&v).unwrap(), 91);
    let c = community();
    c.validate().unwrap();
    check(
        ClientMessage::Community(c),
        COMMUNITY,
        &to_vec(&c).unwrap(),
        93,
    );
    for (after, size) in [(None, 31), (Some(0), 31), (Some(u32::MAX), 35)] {
        let r = PageRequest {
            after,
            ..tracking()
        };
        r.validate_for(PLAYER, u32::MAX).unwrap();
        check(
            ClientMessage::Tracking(r),
            TRACKING,
            &to_vec(&r).unwrap(),
            size,
        );
        assert!(r.validate_for(PLAYER - 1, u32::MAX).is_err());
        assert!(r.validate_for(PLAYER, 1).is_err());
    }
}

#[test]
fn malformed_envelopes_keep_the_inner_validation_boundaries() {
    for (player_id, generation, request_id) in [
        (0, 1, 1),
        (PLAYER + 1, 1, 1),
        (1, 0, 1),
        (1, 1, 0),
        (1, 1, MAX + 1),
    ] {
        // Vehicle ranges are checked explicitly by vehicle_command after
        // decoding. The other two codecs validate during deserialization.
        let v = VehicleRequest {
            player_id,
            generation,
            request_id,
            ..vehicle()
        };
        let bytes = to_vec(&ClientMessage::Vehicle(v)).unwrap();
        let ClientMessage::Vehicle(decoded) = from_slice(&bytes).unwrap() else {
            panic!("expected vehicle")
        };
        assert!(!decoded.valid());

        let c = Request {
            player_id,
            generation,
            request_id,
            ..community()
        };
        assert!(c.validate().is_err());
        let bytes = to_vec(&ClientMessage::Community(c)).unwrap();
        assert!(from_slice::<ClientMessage>(&bytes).is_err());

        let r = PageRequest {
            player_id,
            generation,
            request_id,
            ..tracking()
        };
        assert!(to_vec(&ClientMessage::Tracking(r)).is_err());
        let mut bytes = TRACKING.to_vec();
        bytes.extend(to_vec(&(player_id, generation, request_id, r.after)).unwrap());
        assert!(from_slice::<ClientMessage>(&bytes).is_err());
    }
}

#[test]
fn malformed_actions_and_missing_cursor_fail_closed() {
    let v = VehicleRequest {
        pitch: f32::NAN,
        ..vehicle()
    };
    let bytes = to_vec(&ClientMessage::Vehicle(v)).unwrap();
    let ClientMessage::Vehicle(decoded) = from_slice(&bytes).unwrap() else {
        panic!("expected vehicle")
    };
    assert!(!decoded.valid());
    // Mount indices, unlike numeric intent ranges, are decoded by the
    // inner codec. An unknown one cannot become an operation.
    let remove = VehicleRequest {
        action: VehicleAction::Operate {
            target: VehicleTarget { id: 1, revision: 1 },
            inventory_revision: 0,
            operation: VehicleOperation::Remove {
                mount: exa_model::vehicle::VehicleSlot::ALL[0],
            },
        },
        ..vehicle()
    };
    let mut bytes = to_vec(&ClientMessage::Vehicle(remove)).unwrap();
    assert_eq!(bytes.last(), Some(&0));
    *bytes.last_mut().unwrap() = 5;
    assert!(from_slice::<ClientMessage>(&bytes).is_err());

    let mut c = community();
    c.action = Action::View { id: 1 };
    assert!(from_slice::<ClientMessage>(&to_vec(&ClientMessage::Community(c)).unwrap()).is_err());

    let mut bytes = TRACKING.to_vec();
    bytes.extend(to_vec(&(1, 1, 1)).unwrap());
    assert!(from_slice::<ClientMessage>(&bytes).is_err());
    for (tag, wrong) in [
        (VEHICLE, to_vec(&community()).unwrap()),
        (COMMUNITY, to_vec(&vehicle()).unwrap()),
        (TRACKING, to_vec(&vehicle()).unwrap()),
    ] {
        assert!(from_slice::<ClientMessage>(&[tag, &wrong].concat()).is_err());
    }
}

#[test]
fn login_preserves_the_claimed_version_for_the_exact_server_check() {
    for claimed in [35, 36, 37, 38] {
        let bytes = to_vec(&ClientMessage::Login {
            version: claimed,
            player_name: "alice".into(),
            player_uuid: [1; 16],
        })
        .unwrap();
        let ClientMessage::Login { version, .. } = from_slice(&bytes).unwrap() else {
            panic!("expected login")
        };
        assert_eq!(version, claimed);
        assert_eq!(version == PROTOCOL_VERSION, claimed == 37);
    }
}
