use super::*;
use VehicleError::*;
use VehicleSlot::*;

const PARKED: ServiceContext = ServiceContext {
    occupied: false,
    moving: false,
    cargo_nonempty: false,
};

const LOADED: ServiceContext = ServiceContext {
    cargo_nonempty: true,
    ..PARKED
};

fn build(slots: &[VehicleSlot]) -> VehicleAssembly {
    let mut vehicle = VehicleAssembly::default();
    for &slot in slots {
        vehicle.install(PARKED, slot, slot.part()).unwrap();
    }
    vehicle
}

fn fueled() -> VehicleAssembly {
    let mut vehicle = build(&VehicleSlot::ALL);
    vehicle.load_one(PARKED, "exa:coal_ore").unwrap();
    vehicle
}

fn rejected<T: std::fmt::Debug>(
    mut vehicle: VehicleAssembly,
    expected: VehicleError,
    action: impl FnOnce(&mut VehicleAssembly) -> Result<T, VehicleError>,
) {
    let before = vehicle;
    assert_eq!(action(&mut vehicle).unwrap_err(), expected);
    assert_eq!(vehicle, before);
}

#[test]
fn request_identity_only_names_an_existing_vehicle() {
    use VehicleAction::*;
    let target = VehicleTarget {
        id: 23,
        revision: 17,
    };
    for action in [
        Inspect { id: 23 },
        Board { target },
        Leave { id: 23 },
        Operate {
            target,
            inventory_revision: 12,
            operation: VehicleOperation::RecoverFrame,
        },
    ] {
        assert_eq!(action.requested_id(), Some(23));
    }
    let create = PlaceFrame {
        ground: [23, 4, -3],
        source: 1,
        inventory_revision: 17,
    };
    assert_eq!(create.requested_id(), None);
    assert_eq!(Close.requested_id(), None);
}

#[test]
fn stable_item_ids_are_exact_and_distinct_from_mounts() {
    let ids = [
        "exa:vehicle/frame",
        "exa:vehicle/axle",
        "exa:vehicle/seat",
        "exa:vehicle/engine",
        "exa:vehicle/cargo_box",
    ];
    assert_eq!(VehiclePart::ALL.map(VehiclePart::item_id), ids);
    for (part, id) in VehiclePart::ALL.into_iter().zip(ids) {
        assert_eq!(VehiclePart::from_item(id), Some(part));
        for invalid in [format!("{id} "), format!("{id}/"), id.to_uppercase()] {
            assert_eq!(VehiclePart::from_item(&invalid), None);
        }
    }
    for invalid in [
        "",
        "exa:vehicle/",
        "exa:vehicle/front_axle",
        "exa:axle",
        "exa:utility/engine",
    ] {
        assert_eq!(VehiclePart::from_item(invalid), None);
    }
    assert_eq!(FrontAxle.part(), VehiclePart::Axle);
    assert_eq!(RearAxle.part(), VehiclePart::Axle);
    assert_eq!(Seat.part(), VehiclePart::Seat);
    assert_eq!(Engine.part(), VehiclePart::Engine);
    assert_eq!(CargoBox.part(), VehiclePart::CargoBox);
}

#[test]
fn each_mount_rejects_wrong_parts_duplicates_and_empty_removal() {
    for slot in VehicleSlot::ALL {
        let mut vehicle = VehicleAssembly::default();
        assert_eq!(vehicle.check_recovery(PARKED), Ok(()));
        rejected(vehicle, Missing(slot), |v| v.remove(PARKED, slot));
        rejected(vehicle, Missing(slot), |v| v.impact(slot, u32::MAX));
        rejected(vehicle, Missing(slot), |v| {
            v.repair(PARKED, slot, slot.repair_item())
        });
        for part in VehiclePart::ALL {
            if part != slot.part() {
                rejected(vehicle, WrongPart, |v| v.install(PARKED, slot, part));
            }
        }
        vehicle.install(PARKED, slot, slot.part()).unwrap();
        assert_eq!(vehicle.check_recovery(PARKED), Err(PartsInstalled));
        assert_eq!(vehicle.durability(slot), Some(100));
        rejected(vehicle, AlreadyInstalled(slot), |v| {
            v.install(PARKED, slot, slot.part())
        });
        assert_eq!(vehicle.remove(PARKED, slot), Ok(slot.part()));
        assert_eq!(vehicle, VehicleAssembly::default());
    }
}

#[test]
fn assemble_in_any_order_then_switch_from_pedals_to_power_and_back() {
    let mut vehicle = build(&[Seat, RearAxle]);
    assert_eq!(vehicle.check_pedal(), Err(Missing(FrontAxle)));
    vehicle
        .install(PARKED, FrontAxle, VehiclePart::Axle)
        .unwrap();
    assert_eq!(vehicle.check_pedal(), Ok(()));
    assert_eq!(vehicle.check_boost(), Err(Missing(Engine)));
    assert_eq!(vehicle.cargo_slots(), 0);
    assert_eq!(vehicle.check_deposit(), Err(Missing(CargoBox)));
    vehicle
        .install(PARKED, Engine, VehiclePart::Engine)
        .unwrap();
    assert_eq!(vehicle.check_boost(), Err(InsufficientFuel));
    assert_eq!(vehicle.load_one(PARKED, "exa:plank"), Ok(60_000_000));
    assert_eq!(vehicle.check_boost(), Ok(()));
    assert_eq!(vehicle.consume_drive(59_999_999), Ok(()));
    assert_eq!(vehicle.fuel_millijoules(), 1);
    rejected(vehicle, InsufficientFuel, |v| v.consume_drive(2));
    assert_eq!(vehicle.consume_drive(1), Ok(()));
    assert_eq!(vehicle.check_boost(), Err(InsufficientFuel));
    assert_eq!(vehicle.check_pedal(), Ok(()));
    assert_eq!(vehicle.remove(PARKED, Engine), Ok(VehiclePart::Engine));
    assert_eq!(vehicle.check_pedal(), Ok(()));
}

#[test]
fn disassembly_preserves_cargo_and_fuel_until_explicitly_emptied() {
    let mut vehicle = fueled();
    assert_eq!(vehicle.cargo_slots(), 9);
    assert_eq!(vehicle.check_deposit(), Ok(()));
    rejected(vehicle, CargoNotEmpty, |v| v.remove(LOADED, CargoBox));
    rejected(vehicle, FuelRemaining, |v| v.remove(LOADED, Engine));
    for slot in [RearAxle, Seat, FrontAxle] {
        assert_eq!(vehicle.remove(LOADED, slot), Ok(slot.part()));
    }
    assert_eq!(vehicle.discard_fuel(LOADED), Ok(960_000_000));
    assert_eq!(vehicle.discard_fuel(LOADED), Ok(0));
    assert_eq!(vehicle.remove(LOADED, Engine), Ok(VehiclePart::Engine));
    assert_eq!(vehicle.check_recovery(LOADED), Err(PartsInstalled));
    assert_eq!(vehicle.remove(PARKED, CargoBox), Ok(VehiclePart::CargoBox));
    assert_eq!(vehicle.cargo_slots(), 0);
    assert_eq!(vehicle.check_recovery(LOADED), Err(CargoNotEmpty));
    rejected(vehicle, CargoNotEmpty, |v| {
        v.install(LOADED, CargoBox, VehiclePart::CargoBox)
    });
    assert_eq!(vehicle.check_recovery(PARKED), Ok(()));
}

#[test]
fn all_service_requires_a_stationary_unoccupied_vehicle() {
    let mut vehicle = build(&[Seat, Engine]);
    vehicle.load_one(PARKED, "exa:wood").unwrap();
    vehicle.impact(Seat, 3_000).unwrap();
    for (ctx, err) in [
        (
            ServiceContext {
                occupied: true,
                ..PARKED
            },
            Occupied,
        ),
        (
            ServiceContext {
                moving: true,
                ..PARKED
            },
            Moving,
        ),
    ] {
        assert_eq!(VehicleAssembly::default().check_recovery(ctx), Err(err));
        rejected(vehicle, err, |v| {
            v.install(ctx, FrontAxle, VehiclePart::Axle)
        });
        rejected(vehicle, err, |v| v.remove(ctx, Engine));
        rejected(vehicle, err, |v| v.repair(ctx, Seat, Seat.repair_item()));
        rejected(vehicle, err, |v| v.load_one(ctx, "exa:plank"));
        rejected(vehicle, err, |v| v.discard_fuel(ctx));
    }
}

#[test]
fn each_required_part_independently_gates_pedaling_and_boost() {
    for slot in [FrontAxle, RearAxle, Seat] {
        let mut vehicle = fueled();
        vehicle.remove(PARKED, slot).unwrap();
        assert_eq!(vehicle.check_pedal(), Err(Missing(slot)));
        rejected(vehicle, Missing(slot), |v| v.consume_drive(1));
        vehicle.install(PARKED, slot, slot.part()).unwrap();
        assert_eq!(vehicle.impact(slot, 12_000), Ok(100));
        assert_eq!(vehicle.check_pedal(), Err(Broken(slot)));
        assert_eq!(vehicle.check_boost(), Err(Broken(slot)));
        rejected(vehicle, Broken(slot), |v| v.consume_drive(1));
        assert_eq!(vehicle.repair(PARKED, slot, slot.repair_item()), Ok(50));
        assert_eq!(vehicle.check_boost(), Ok(()));
    }
}

#[test]
fn impact_uses_normal_speed_and_never_wraps_or_spills_to_other_mounts() {
    let mut vehicle = fueled();
    for (speed, loss) in [
        (0, 0),
        (2_000, 0),
        (2_001, 1),
        (2_100, 1),
        (2_101, 2),
        (u32::MAX, 96),
        (u32::MAX, 0),
    ] {
        assert_eq!(vehicle.impact(FrontAxle, speed), Ok(loss));
    }
    assert_eq!(vehicle.durability(FrontAxle), Some(0));
    assert_eq!(vehicle.durability(RearAxle), Some(100));
    assert_eq!(vehicle.fuel_millijoules(), FUEL_CAPACITY_MILLIJOULES);
}

#[test]
fn damage_cannot_be_reset_by_reinstalling_or_repairing_with_wrong_material() {
    for slot in VehicleSlot::ALL {
        let mut vehicle = build(&[slot]);
        let material = match slot {
            Seat | CargoBox => "exa:plank",
            _ => "exa:craft/scrap",
        };
        rejected(vehicle, Undamaged, |v| v.repair(PARKED, slot, material));
        assert_eq!(vehicle.impact(slot, 8_500), Ok(65));
        rejected(vehicle, AlreadyInstalled(slot), |v| {
            v.install(PARKED, slot, slot.part())
        });
        rejected(vehicle, NeedsRepair(slot), |v| v.remove(PARKED, slot));
        rejected(vehicle, WrongMaterial, |v| {
            v.repair(PARKED, slot, "exa:wood")
        });
        let mut candidate = vehicle;
        assert_eq!(candidate.repair(PARKED, slot, material), Ok(50));
        assert_eq!(vehicle.durability(slot), Some(35));
        rejected(candidate, NeedsRepair(slot), |v| v.remove(PARKED, slot));
        assert_eq!(candidate.repair(PARKED, slot, material), Ok(15));
        assert_eq!(candidate.remove(PARKED, slot), Ok(slot.part()));
    }
}

#[test]
fn broken_optional_parts_keep_contents_and_pedal_access() {
    let mut vehicle = fueled();
    for slot in [CargoBox, Engine] {
        assert_eq!(vehicle.impact(slot, u32::MAX), Ok(100));
        rejected(vehicle, NeedsRepair(slot), |v| v.remove(PARKED, slot));
    }
    assert_eq!(vehicle.check_pedal(), Ok(()));
    assert_eq!(vehicle.check_boost(), Err(Broken(Engine)));
    rejected(vehicle, Broken(Engine), |v| v.load_one(LOADED, "exa:wood"));
    rejected(vehicle, Broken(Engine), |v| v.consume_drive(1));
    assert_eq!(vehicle.cargo_slots(), 9);
    assert_eq!(vehicle.check_deposit(), Err(Broken(CargoBox)));
    let mut drained = vehicle;
    assert_eq!(drained.discard_fuel(LOADED), Ok(FUEL_CAPACITY_MILLIJOULES));
    assert_eq!(vehicle.repair(LOADED, Engine, "exa:craft/scrap"), Ok(50));
    assert_eq!(vehicle.repair(LOADED, CargoBox, "exa:plank"), Ok(50));
    assert_eq!(vehicle.check_deposit(), Ok(()));
    assert_eq!(vehicle.check_boost(), Ok(()));
    assert_eq!(vehicle.fuel_millijoules(), FUEL_CAPACITY_MILLIJOULES);
}

#[test]
fn all_r6_fuels_fit_only_as_whole_items_with_exact_accounting() {
    for (id, count) in [
        ("exa:coal_ore", 1),
        ("exa:wood", 4),
        ("exa:birch_wood", 4),
        ("exa:pine_wood", 4),
        ("exa:plank", 16),
    ] {
        let mut vehicle = build(&VehicleSlot::ALL);
        let credit = fuel_millijoules(id).unwrap();
        for _ in 0..count {
            assert_eq!(vehicle.load_one(PARKED, id), Ok(credit));
        }
        assert_eq!(vehicle.fuel_millijoules(), FUEL_CAPACITY_MILLIJOULES);
        rejected(vehicle, FuelCapacityExceeded, |v| v.load_one(PARKED, id));
        vehicle.consume_drive(credit - 1).unwrap();
        rejected(vehicle, FuelCapacityExceeded, |v| v.load_one(PARKED, id));
        vehicle.consume_drive(1).unwrap();
        assert_eq!(vehicle.load_one(PARKED, id), Ok(credit));
        assert_eq!(vehicle.discard_fuel(PARKED), Ok(FUEL_CAPACITY_MILLIJOULES));
        assert_eq!(vehicle.fuel_millijoules(), 0);
    }
}

#[test]
fn fuel_requires_an_engine_valid_item_and_affordable_positive_load() {
    let bare = VehicleAssembly::default();
    rejected(bare, Missing(Engine), |v| v.load_one(PARKED, "exa:wood"));
    rejected(bare, Missing(Engine), |v| v.discard_fuel(PARKED));
    let vehicle = fueled();
    for id in ["", "wood", "exa:coal", "exa:vehicle/engine"] {
        rejected(vehicle, InvalidFuel, |v| v.load_one(PARKED, id));
    }
    rejected(vehicle, ZeroLoad, |v| v.consume_drive(0));
    rejected(vehicle, InsufficientFuel, |v| v.consume_drive(u64::MAX));
    rejected(vehicle, InsufficientFuel, |v| {
        v.consume_drive(FUEL_CAPACITY_MILLIJOULES + 1)
    });
}

#[test]
fn restore_rejects_unbounded_values_and_orphaned_fuel() {
    for slot in VehicleSlot::ALL {
        for invalid in [101, u8::MAX] {
            let mut fields = AssemblyFields::default();
            match slot {
                FrontAxle => fields.front_axle = Some(invalid),
                RearAxle => fields.rear_axle = Some(invalid),
                Seat => fields.seat = Some(invalid),
                Engine => fields.engine = Some(invalid),
                CargoBox => fields.cargo_box = Some(invalid),
            }
            assert_eq!(
                VehicleAssembly::from_fields(fields),
                Err(InvalidDurability(slot))
            );
        }
    }
    for fuel in [FUEL_CAPACITY_MILLIJOULES + 1, u64::MAX] {
        let fields = AssemblyFields {
            fuel_millijoules: fuel,
            ..fueled().fields()
        };
        assert_eq!(
            VehicleAssembly::from_fields(fields),
            Err(FuelCapacityExceeded)
        );
    }
    let fields = AssemblyFields {
        engine: None,
        fuel_millijoules: 1,
        ..fueled().fields()
    };
    assert_eq!(VehicleAssembly::from_fields(fields), Err(Missing(Engine)));
}

#[test]
fn raw_round_trip_preserves_mount_identity_absence_breakage_and_residual_fuel() {
    let mut vehicle = fueled();
    vehicle.consume_drive(1).unwrap();
    vehicle.remove(PARKED, Seat).unwrap();
    vehicle.impact(FrontAxle, 3_000).unwrap();
    vehicle.impact(RearAxle, 11_900).unwrap();
    vehicle.impact(Engine, u32::MAX).unwrap();
    assert_eq!(
        vehicle.fields(),
        AssemblyFields {
            front_axle: Some(90),
            rear_axle: Some(1),
            seat: None,
            engine: Some(0),
            cargo_box: Some(100),
            fuel_millijoules: 959_999_999,
        }
    );
    for original in [VehicleAssembly::default(), vehicle, fueled()] {
        assert_eq!(
            VehicleAssembly::from_fields(original.fields()),
            Ok(original)
        );
    }
}
