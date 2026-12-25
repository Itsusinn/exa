use super::*;
use crate::{ITEM_STACK_LIMIT, WORLD_HEIGHT, WORLD_LIMIT};
use std::f32::consts::TAU;

mod cargo;

const TARGET: VehicleTarget = VehicleTarget {
    id: (1 << 53) + 1,
    revision: MAX - 2,
};
const DRIVER: Driver = Driver {
    player_id: i32::MAX as u32,
    yaw: -TAU,
    pitch: 1.5,
};

fn roundtrip<T: Serialize + serde::de::DeserializeOwned + std::fmt::Debug + PartialEq>(
    label: &str,
    value: &T,
    budget: usize,
) -> Vec<u8> {
    let bytes = rmp_serde::to_vec(value).unwrap();
    println!("{label}: {} bytes (budget {budget})", bytes.len());
    assert!(bytes.len() <= budget, "{label}");
    assert_eq!(&rmp_serde::from_slice::<T>(&bytes).unwrap(), value);
    bytes
}

fn request(action: VehicleAction) -> VehicleRequest {
    VehicleRequest {
        player_id: DRIVER.player_id,
        generation: u32::MAX,
        request_id: MAX,
        yaw: TAU,
        pitch: -1.5,
        action,
    }
}

fn operate(operation: VehicleOperation) -> VehicleAction {
    VehicleAction::Operate {
        target: TARGET,
        inventory_revision: MAX - 1,
        operation,
    }
}

#[test]
fn malformed_envelopes_cannot_enter_simulation() {
    let req = request(VehicleAction::Leave { id: TARGET.id });
    for bad in [
        VehicleRequest {
            player_id: 0,
            ..req
        },
        VehicleRequest {
            generation: 0,
            ..req
        },
        VehicleRequest {
            request_id: 0,
            ..req
        },
    ] {
        assert!(bad.interaction().is_none());
    }
}

#[test]
fn all_intents_preserve_integer_identity_slots_and_confirmation() {
    use VehicleAction::*;
    use VehicleOperation::*;
    let check = |action| {
        let req = request(action);
        assert!(req.valid());
        roundtrip(&format!("{action:?}"), &req, 128);
    };
    for action in [
        PlaceFrame {
            ground: [-WORLD_LIMIT, WORLD_HEIGHT - 1, WORLD_LIMIT - 1],
            source: 35,
            inventory_revision: MAX - 1,
        },
        PlaceFrame {
            ground: [0; 3],
            source: 0,
            inventory_revision: 0,
        },
        Inspect { id: MAX },
        Close,
        Board { target: TARGET },
        Leave { id: MAX },
        Operate {
            target: TARGET,
            inventory_revision: 0,
            operation: RecoverFrame,
        },
        operate(RecoverFrame),
        operate(LoadFuel { source: 35 }),
        // Confirming a discard does not increment the bag revision.
        Operate {
            target: TARGET,
            inventory_revision: MAX,
            operation: DiscardFuel {
                expected_millijoules: FUEL_CAPACITY_MILLIJOULES,
            },
        },
        operate(DiscardFuel {
            expected_millijoules: FUEL_CAPACITY_MILLIJOULES - 1,
        }),
        operate(Deposit {
            cargo_slot: 8,
            from: 35,
            quantity: ITEM_STACK_LIMIT,
        }),
        operate(Withdraw {
            cargo_slot: 0,
            target: None,
            quantity: 1,
        }),
        operate(Withdraw {
            cargo_slot: 8,
            target: Some(35),
            quantity: ITEM_STACK_LIMIT,
        }),
    ] {
        check(action);
    }
    for mount in VehicleSlot::ALL {
        check(operate(Install { mount, source: 35 }));
        check(operate(Remove { mount }));
        check(operate(Repair { mount, source: 0 }));
    }
}

#[test]
fn wire_mount_indices_are_fixed_and_unknown_ones_fail_to_decode() {
    #[derive(Serialize)]
    enum Raw {
        Remove { mount: u8 },
    }
    let raw = |mount| rmp_serde::to_vec(&Raw::Remove { mount }).unwrap();
    for (index, mount) in VehicleSlot::ALL.into_iter().enumerate() {
        assert_eq!(
            rmp_serde::to_vec(&VehicleOperation::Remove { mount }).unwrap(),
            raw(index as u8)
        );
    }
    for index in [5, u8::MAX] {
        assert!(rmp_serde::from_slice::<VehicleOperation>(&raw(index)).is_err());
    }
}

#[test]
fn placement_rejects_an_extra_client_pose() {
    #[derive(Serialize)]
    enum Raw {
        PlaceFrame {
            ground: [i32; 3],
            source: u8,
            inventory_revision: u64,
            anchor: [f32; 3],
        },
    }
    let raw = Raw::PlaceFrame {
        ground: [0; 3],
        source: 0,
        inventory_revision: 0,
        anchor: [1., 2., 3.],
    };
    let bytes = rmp_serde::to_vec_named(&raw).unwrap();
    assert!(rmp_serde::from_slice::<VehicleAction>(&bytes).is_err());
}

#[test]
fn reject_bad_stream_ids_targets_and_placement() {
    use VehicleAction::*;
    let req = request(Close);
    assert!(!VehicleRequest {
        generation: 0,
        ..req
    }
    .valid());
    for id in [0, MAX + 1, u64::MAX] {
        assert!(!VehicleRequest {
            request_id: id,
            ..req
        }
        .valid());
        assert!(!request(Inspect { id }).valid());
        assert!(!request(Leave { id }).valid());
        for target in [
            VehicleTarget { id, ..TARGET },
            VehicleTarget {
                revision: id,
                ..TARGET
            },
        ] {
            assert!(!request(Board { target }).valid());
            assert!(!request(Operate {
                target,
                inventory_revision: 0,
                operation: VehicleOperation::RecoverFrame
            })
            .valid());
            assert!(VehicleSnapshot { target, ..moving() }
                .validated_assembly()
                .is_none());
        }
    }
    for (ground, source, inventory_revision) in [
        ([WORLD_LIMIT, 0, 0], 0, 0),
        ([0, -1, 0], 0, 0),
        ([0, WORLD_HEIGHT, 0], 0, 0),
        ([0; 3], 36, 0),
        ([0; 3], 0, MAX + 1),
    ] {
        assert!(!request(PlaceFrame {
            ground,
            source,
            inventory_revision
        })
        .valid());
    }
    assert!(!request(Operate {
        target: TARGET,
        inventory_revision: MAX + 1,
        operation: VehicleOperation::RecoverFrame
    })
    .valid());
}

#[test]
fn reject_invalid_slots_quantities_and_discard() {
    use VehicleOperation::*;
    let mount = VehicleSlot::Seat;
    for operation in [
        Install { mount, source: 36 },
        Repair {
            mount,
            source: u8::MAX,
        },
        LoadFuel { source: 36 },
        DiscardFuel {
            expected_millijoules: 0,
        },
        DiscardFuel {
            expected_millijoules: FUEL_CAPACITY_MILLIJOULES + 1,
        },
        Deposit {
            cargo_slot: 9,
            from: 0,
            quantity: 1,
        },
        Deposit {
            cargo_slot: 8,
            from: 36,
            quantity: 1,
        },
        Withdraw {
            cargo_slot: 9,
            target: None,
            quantity: 1,
        },
        Withdraw {
            cargo_slot: 0,
            target: Some(36),
            quantity: 1,
        },
    ] {
        assert!(!request(operate(operation)).valid(), "{operation:?}");
    }
    for quantity in [0, ITEM_STACK_LIMIT + 1, u32::MAX] {
        assert!(!request(operate(Deposit {
            cargo_slot: 0,
            from: 0,
            quantity
        }))
        .valid());
        assert!(!request(operate(Withdraw {
            cargo_slot: 0,
            target: None,
            quantity
        }))
        .valid());
    }
}

fn moving() -> VehicleSnapshot {
    VehicleSnapshot::new(
        TARGET,
        [-7.5, 4., 10.],
        TAU,
        -350,
        VehicleAssembly::from_fields(AssemblyFields {
            front_axle: Some(100),
            rear_axle: Some(80),
            seat: Some(1),
            engine: Some(0),
            cargo_box: Some(0),
            fuel_millijoules: FUEL_CAPACITY_MILLIJOULES - 1,
        })
        .unwrap(),
        Some(DRIVER),
    )
    .unwrap()
}

#[test]
fn public_wire_has_only_display_and_prediction_facts() {
    let row = moving();
    let bytes = roundtrip("public occupied", &row, 96);
    // Independent compact schema: no cargo, inventories, UUIDs or private fields.
    let expected = (
        (TARGET.id, TARGET.revision),
        row.anchor,
        TAU,
        -350_i32,
        [100_u8, 80, 1, 0, 0],
        FUEL_CAPACITY_MILLIJOULES - 1,
        (DRIVER.player_id, -TAU, 1.5_f32),
    );
    assert_eq!(bytes, rmp_serde::to_vec(&expected).unwrap());
    let assembly = row.validated_assembly().unwrap();
    assert!(assembly.check_pedal().is_ok());
    assert!(assembly.check_boost().is_err());
    assert_eq!(assembly.fuel_millijoules(), FUEL_CAPACITY_MILLIJOULES - 1);
    let forward = VehicleSnapshot {
        speed_mm_s: 150,
        ..row
    };
    assert_eq!(forward.validated_assembly(), Some(assembly));
    roundtrip("public forward", &forward, 96);
    let mut wide = row;
    // Exercise maximum signed wire width only. Real speed needs DriveState.
    wide.speed_mm_s = i32::MIN;
    roundtrip("public signed width", &wide, 96);
}

#[test]
fn assembly_roundtrip_keeps_missing_broken_and_working_mounts_distinct() {
    use VehicleSlot::*;
    assert_eq!(
        VehicleSlot::ALL,
        [FrontAxle, RearAxle, Seat, Engine, CargoBox]
    );
    for fields in [
        AssemblyFields::default(),
        AssemblyFields {
            front_axle: None,
            rear_axle: Some(0),
            seat: Some(11),
            engine: Some(0),
            cargo_box: Some(82),
            fuel_millijoules: FUEL_CAPACITY_MILLIJOULES,
        },
        AssemblyFields {
            front_axle: Some(1),
            rear_axle: Some(2),
            seat: Some(3),
            engine: Some(4),
            cargo_box: Some(5),
            fuel_millijoules: 1,
        },
    ] {
        let assembly = VehicleAssembly::from_fields(fields).unwrap();
        let row = VehicleSnapshot::new(
            VehicleTarget {
                id: MAX,
                revision: MAX,
            },
            [1., 2., 3.],
            0.,
            0,
            assembly,
            None,
        )
        .unwrap();
        let bytes = roundtrip("public parked", &row, 96);
        let decoded: VehicleSnapshot = rmp_serde::from_slice(&bytes).unwrap();
        assert_eq!(decoded.validated_assembly(), Some(assembly));
    }
}

#[test]
fn occupied_impact_allows_stopped_broken_axle_but_not_missing_axle() {
    let row = moving();
    assert!(VehicleSnapshot {
        driver: None,
        ..row
    }
    .validated_assembly()
    .is_none());
    for axle in [0, 1] {
        let mut impact = row;
        impact.durability[axle] = Some(0);
        assert!(impact.validated_assembly().is_none());
        impact.speed_mm_s = 0;
        assert!(impact.validated_assembly().is_some());
        roundtrip("public impact", &impact, 96);
        impact.durability[axle] = None;
        assert!(impact.validated_assembly().is_none());
    }
    for hp in [None, Some(0)] {
        let mut stopped = row;
        stopped.speed_mm_s = 0;
        stopped.durability[2] = hp;
        assert!(stopped.validated_assembly().is_none());
    }
    for slot in 0..5 {
        let mut invalid = row;
        invalid.durability[slot] = Some(101);
        assert!(invalid.validated_assembly().is_none());
    }
    let mut no_engine = row;
    no_engine.durability[3] = None;
    assert!(no_engine.validated_assembly().is_none());
    assert!(VehicleSnapshot {
        fuel_millijoules: FUEL_CAPACITY_MILLIJOULES + 1,
        ..row
    }
    .validated_assembly()
    .is_none());
}

#[test]
fn invalid_player_and_view_are_rejected_for_requests_and_drivers() {
    let req = request(VehicleAction::Close);
    let row = moving();
    let bad_driver = |driver| {
        assert!(VehicleSnapshot {
            driver: Some(driver),
            ..row
        }
        .validated_assembly()
        .is_none())
    };
    for player_id in [0, 1 << 31, u32::MAX] {
        assert!(!VehicleRequest { player_id, ..req }.valid());
        bad_driver(Driver {
            player_id,
            ..DRIVER
        });
    }
    for yaw in [
        f32::NAN,
        f32::INFINITY,
        f32::NEG_INFINITY,
        TAU + 0.01,
        -TAU - 0.01,
    ] {
        assert!(!VehicleRequest { yaw, ..req }.valid());
        bad_driver(Driver { yaw, ..DRIVER });
        assert!(VehicleSnapshot { yaw, ..row }
            .validated_assembly()
            .is_none());
    }
    for pitch in [f32::NAN, f32::INFINITY, -1.51, 1.51] {
        assert!(!VehicleRequest { pitch, ..req }.valid());
        bad_driver(Driver { pitch, ..DRIVER });
    }
    for anchor in [
        [f32::NAN, 0., 0.],
        [0., f32::INFINITY, 0.],
        [0., 0., f32::NEG_INFINITY],
        [0., -1., 0.],
    ] {
        assert!(VehicleSnapshot { anchor, ..row }
            .validated_assembly()
            .is_none());
    }
}

#[test]
fn private_result_keeps_failures_and_removed_targets_and_bounds_utf8_bytes() {
    let message = "车".repeat(42) + "ok";
    assert_eq!(message.len(), VEHICLE_MESSAGE_BYTES);
    let full = VehicleResult {
        request_id: MAX,
        success: true,
        id: Some(MAX),
        revision: Some(MAX),
        message,
    };
    for (success, id, revision) in [
        (true, Some(MAX), Some(MAX)),
        (true, Some(TARGET.id), None),
        (false, Some(MAX), None),
        (false, Some(TARGET.id), Some(TARGET.revision)),
        (false, None, None),
        (true, None, None),
    ] {
        let result = VehicleResult {
            success,
            id,
            revision,
            ..full.clone()
        };
        assert!(result.valid());
        roundtrip("private result", &result, 160);
    }
    assert!(!VehicleResult {
        id: None,
        ..full.clone()
    }
    .valid());
    for n in [0, MAX + 1] {
        assert!(!VehicleResult {
            id: Some(n),
            ..full.clone()
        }
        .valid());
        assert!(!VehicleResult {
            revision: Some(n),
            ..full.clone()
        }
        .valid());
        assert!(!VehicleResult {
            request_id: n,
            ..full.clone()
        }
        .valid());
    }
    let mut long = full;
    long.message.push('!');
    assert!(!long.valid());
    assert!(rmp_serde::to_vec(&long).is_err());
    let raw = (
        long.request_id,
        long.success,
        long.id,
        long.revision,
        long.message,
    );
    assert!(rmp_serde::from_slice::<VehicleResult>(&rmp_serde::to_vec(&raw).unwrap()).is_err());
}

#[test]
fn private_result_rejects_controls_and_unicode_line_breaks_in_both_directions() {
    for ch in [
        '\0', '\t', '\r', '\n', '\u{1b}', '\u{7f}', '\u{85}', '\u{2028}', '\u{2029}',
    ] {
        let result = VehicleResult {
            request_id: 1,
            success: false,
            id: Some(TARGET.id),
            revision: None,
            message: format!("车辆{ch}不可达"),
        };
        assert!(!result.valid(), "{ch:?}");
        assert!(rmp_serde::to_vec(&result).is_err(), "{ch:?}");
        let raw = (
            result.request_id,
            result.success,
            result.id,
            result.revision,
            result.message,
        );
        let bytes = rmp_serde::to_vec(&raw).unwrap();
        assert!(
            rmp_serde::from_slice::<VehicleResult>(&bytes).is_err(),
            "{ch:?}"
        );
    }
}
