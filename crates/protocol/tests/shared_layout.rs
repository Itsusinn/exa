//! Compact MessagePack fixtures from protocol 37 before moving the shared model.
use exa_protocol::{
    inventory::PlayerInventory,
    types::InventoryEntry,
    vehicle::{VehicleAction, VehicleOperation, VehicleRequest, VehicleSlot, VehicleTarget},
    voxel::{Body, BodyPart, PlayerInput, Wound},
    ClientMessage, ItemInstance, PipeAnchor,
};
use serde::{de::DeserializeOwned, Serialize};

fn check<T: Serialize + DeserializeOwned + PartialEq + std::fmt::Debug>(value: T, bytes: &[u8]) {
    assert_eq!(rmp_serde::to_vec(&value).unwrap(), bytes);
    assert_eq!(rmp_serde::from_slice::<T>(bytes).unwrap(), value);
}

#[test]
fn motion_and_injuries() {
    check(
        ClientMessage::Input3d {
            generation: 2,
            seq: 3,
            input: PlayerInput {
                forward: 1.,
                strafe: -1.,
                yaw: 2.,
                pitch: 0.5,
                jump: true,
                descend: false,
                sprint: true,
                attack: false,
                pickup: true,
            },
        },
        b"\x81\xa7Input3d\x93\x02\x03\
          \x99\xca\x3f\x80\0\0\xca\xbf\x80\0\0\xca\x40\0\0\0\xca\x3f\0\0\0\
          \xc3\xc2\xc3\xc2\xc3",
    );
    check(
        Body {
            position: [1., 2., 3.],
            velocity: [-1., -2., -3.],
            grounded: true,
        },
        b"\x93\x93\xca\x3f\x80\0\0\xca\x40\0\0\0\xca\x40\x40\0\0\
          \x93\xca\xbf\x80\0\0\xca\xc0\0\0\0\xca\xc0\x40\0\0\xc3",
    );
    check(
        (
            BodyPart::RightLeg,
            Wound {
                damage: 17,
                bleeding: 2,
                bandaged: true,
            },
        ),
        b"\x92\xa8RightLeg\x93\x11\x02\xc3",
    );
}

#[test]
fn inventory_and_legacy_keys() {
    let mut bag = PlayerInventory {
        revision: 42,
        selected: 1,
        ..Default::default()
    };
    bag.slots[1] = Some(InventoryEntry {
        item_id: "exa:crowbar".into(),
        quantity: 1,
        instance: Some(ItemInstance {
            uuid: [7; 16],
            durability: 45,
        }),
    });
    let mut bytes = b"\x93\xdc\0\x24\xc0\x93\xabexa:crowbar\x01\x92\xdc\0\x10".to_vec();
    bytes.extend([7; 16]);
    bytes.push(45);
    bytes.extend([0xc0; 34]);
    bytes.extend([42, 1]);
    check(bag, &bytes);
    let legacy = b"\x82\xa4name\xa9exa:stone\xa8quantity\x02";
    assert_eq!(
        rmp_serde::from_slice::<InventoryEntry>(legacy).unwrap(),
        InventoryEntry {
            item_id: "exa:stone".into(),
            quantity: 2,
            instance: None
        }
    );
}

#[test]
fn device_anchor_and_vehicle_command() {
    check(
        PipeAnchor {
            id: 7,
            revision: 8,
            port: 4,
        },
        b"\x93\x07\x08\x04",
    );
    let command = ClientMessage::Vehicle(VehicleRequest {
        player_id: 1,
        generation: 2,
        request_id: 3,
        yaw: 1.,
        pitch: -1.,
        action: VehicleAction::Operate {
            target: VehicleTarget { id: 4, revision: 5 },
            inventory_revision: 6,
            operation: VehicleOperation::Install {
                mount: VehicleSlot::Engine,
                source: 35,
            },
        },
    });
    check(
        command,
        b"\x81\xa7Vehicle\x96\x01\x02\x03\xca\x3f\x80\0\0\xca\xbf\x80\0\0\
          \x81\xa7Operate\x93\x92\x04\x05\x06\x81\xa7Install\x92\x03\x23",
    );
}
