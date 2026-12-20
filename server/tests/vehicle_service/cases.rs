//! Integration cases use the production item and practice catalogs.
use exa_model::{
    item::ItemInstance,
    progression::{Progression, Skill},
    vehicle::{
        AssemblyFields, ServiceContext, VehicleAssembly, VehicleError, VehiclePart, VehicleSlot,
        VehicleSlot::*, FUEL_CAPACITY_MILLIJOULES, MAX_DURABILITY,
    },
};
use exa_protocol::{InventoryEntry, PlayerInventory};
use exa_server::{items::registry, recipes};
use exa_simulation::{
    crafting::{CraftError, RecipeRequest},
    vehicle::service::{
        ItemChange, ServiceCandidate, ServiceEffect, ServiceError,
        ServiceError::{Inventory, Vehicle},
        ServiceRequest,
        ServiceRequest::*,
        ServiceTarget,
        ServiceTarget::{Existing, Placement},
        VehicleChange,
    },
};

const PARKED: ServiceContext = ServiceContext {
    occupied: false,
    moving: false,
    cargo_nonempty: false,
};
const FRAME: &str = VehiclePart::Frame.item_id();
const AXLE: &str = VehiclePart::Axle.item_id();
const HAMMER: &str = "exa:craft/stone_hammer";
const PLANK: &str = "exa:plank";
const SCRAP: &str = "exa:craft/scrap";
const COAL: &str = "exa:coal_ore";
const TOOLBOX: &str = "exa:furniture/toolbox";

fn stack(id: &str, quantity: u32) -> InventoryEntry {
    InventoryEntry {
        item_id: id.into(),
        quantity,
        instance: None,
    }
}

fn hammer(uuid: u8, durability: u32) -> InventoryEntry {
    InventoryEntry {
        instance: Some(ItemInstance {
            uuid: [uuid; 16],
            durability,
        }),
        ..stack(HAMMER, 1)
    }
}

fn bag(entries: &[(usize, &str, u32)]) -> PlayerInventory {
    let mut bag = PlayerInventory {
        selected: 8,
        revision: 41,
        ..Default::default()
    };
    for &(slot, id, count) in entries {
        bag.slots[slot] = Some(stack(id, count));
    }
    bag
}

fn find(bag: &PlayerInventory, id: &str) -> u8 {
    bag.slots
        .iter()
        .position(|slot| slot.as_ref().is_some_and(|e| e.item_id == id))
        .unwrap() as u8
}

fn parked(assembly: VehicleAssembly) -> ServiceTarget {
    Existing {
        assembly,
        context: PARKED,
    }
}

fn mounted(mount: VehicleSlot) -> VehicleAssembly {
    let mut assembly = VehicleAssembly::default();
    assembly.install(PARKED, mount, mount.part()).unwrap();
    assembly
}

fn engine(fuel_millijoules: u64) -> VehicleAssembly {
    VehicleAssembly::from_fields(AssemblyFields {
        engine: Some(MAX_DURABILITY),
        fuel_millijoules,
        ..Default::default()
    })
    .unwrap()
}

fn run(
    request: ServiceRequest,
    bag: &PlayerInventory,
    target: ServiceTarget,
) -> Result<ServiceCandidate, ServiceError> {
    let before = bag.clone();
    let items = registry().unwrap();
    let preview = request.apply(items, bag, bag.revision, target);
    let recomputed = request.apply(items, bag, bag.revision, target);
    assert_eq!(preview, recomputed);
    assert_eq!(bag, &before);
    if let Ok(candidate) = &recomputed {
        assert_eq!(candidate.inventory.selected, bag.selected);
        assert_eq!(
            candidate.inventory.revision,
            bag.revision + u64::from(candidate.item != ItemChange::Unchanged)
        );
    }
    recomputed
}

fn replaced(candidate: &ServiceCandidate) -> VehicleAssembly {
    let VehicleChange::Replace(assembly) = candidate.vehicle else {
        panic!("expected replacement, got {:?}", candidate.vehicle)
    };
    assembly
}

// Compare every slot, including tools, the selected stack and duplicate supplies.
fn check_debit(before: &PlayerInventory, after: &ServiceCandidate, source: u8, id: &str) {
    assert_eq!(
        after.item,
        ItemChange::Consumed {
            source,
            item_id: id.into()
        }
    );
    let mut expected = before.clone();
    let slot = &mut expected.slots[usize::from(source)];
    let entry = slot.as_mut().unwrap();
    assert_eq!(entry.item_id, id);
    entry.quantity -= 1;
    if entry.quantity == 0 {
        *slot = None;
    }
    expected.revision += 1;
    assert_eq!(after.inventory, expected);
}

fn check_return(before: &PlayerInventory, after: &ServiceCandidate, part: VehiclePart) {
    assert_eq!(after.item, ItemChange::Returned(part));
    assert_eq!(after.effect, ServiceEffect::None);
    let mut differences = before
        .slots
        .iter()
        .zip(&after.inventory.slots)
        .filter(|(a, b)| a != b);
    let (old, new) = differences.next().unwrap();
    let id = part.item_id();
    let units = old.as_ref().map_or(0, |entry| {
        assert_eq!(entry.item_id, id);
        entry.quantity
    });
    assert_eq!(new, &Some(stack(id, units + 1)));
    assert!(differences.next().is_none());
}

fn crafted_kit() -> PlayerInventory {
    let items = registry().unwrap();
    let table = recipes::practice_table().unwrap();
    let mut progress = Progression::new(1).unwrap();
    let mut inventory = bag(&[
        (0, "exa:wood", 3),
        (1, "exa:stone", 2),
        (2, "exa:iron_ore", 10),
        (3, "exa:copper_ore", 1),
        (4, TOOLBOX, 1),
        (35, COAL, 1),
    ]);
    for recipe_id in [
        "exa:plank_from_oak_log",
        "exa:plank_from_oak_log",
        "exa:plank_from_oak_log",
        "exa:craft_stone_hammer",
        "exa:vehicle_frame",
        "exa:vehicle_axle",
        "exa:vehicle_axle",
        "exa:vehicle_seat",
        "exa:dismantle_toolbox",
        "exa:vehicle_engine",
        "exa:vehicle_cargo_box",
    ] {
        let request = RecipeRequest {
            recipe_id,
            expected_revision: inventory.revision,
            target_slot: (recipe_id == "exa:dismantle_toolbox").then(|| find(&inventory, TOOLBOX)),
        };
        let ids: &[[u8; 16]] = if recipe_id == "exa:craft_stone_hammer" {
            &[[7; 16]]
        } else {
            &[]
        };
        let next = request
            .settle_practice(1, items, table, &inventory, &progress, ids)
            .unwrap();
        inventory = next.inventory;
        progress = next.progression;
    }
    assert_eq!(progress.experience(Skill::Mechanics), 16);
    assert_eq!(
        inventory.slots[usize::from(find(&inventory, HAMMER))],
        Some(hammer(7, 23))
    );
    inventory
}

#[test]
fn survival_recipes_to_complete_vehicle_and_back_only_spend_the_fuel() {
    let kit = crafted_kit();
    let frame = find(&kit, FRAME);
    let axles = find(&kit, AXLE);
    assert_eq!(kit.slots[usize::from(axles)], Some(stack(AXLE, 2)));
    let placed = run(PlaceFrame { source: frame }, &kit, Placement).unwrap();
    check_debit(&kit, &placed, frame, FRAME);
    let VehicleChange::Create(mut assembly) = placed.vehicle else {
        panic!("expected creation")
    };
    assert_eq!(assembly, VehicleAssembly::default());
    let mut inventory = placed.inventory;
    for mount in [FrontAxle, RearAxle, Seat, Engine, CargoBox] {
        let id = mount.part().item_id();
        let source = find(&inventory, id);
        if mount.part() == VehiclePart::Axle {
            assert_eq!(source, axles);
        }
        let next = run(Install { mount, source }, &inventory, parked(assembly)).unwrap();
        check_debit(&inventory, &next, source, id);
        assembly = replaced(&next);
        assert_eq!(assembly.durability(mount), Some(MAX_DURABILITY));
        inventory = next.inventory;
    }
    assert_eq!(inventory.len(), 2);
    assembly.check_pedal().unwrap();
    assembly.check_deposit().unwrap();
    assert_eq!(
        run(RecoverFrame, &inventory, parked(assembly)),
        Err(Vehicle(VehicleError::PartsInstalled))
    );
    let powered = run(LoadFuel { source: 35 }, &inventory, parked(assembly)).unwrap();
    check_debit(&inventory, &powered, 35, COAL);
    assembly = replaced(&powered);
    assembly.check_boost().unwrap();
    assert_eq!(assembly.fuel_millijoules(), FUEL_CAPACITY_MILLIJOULES);
    let emptied = run(
        DiscardFuel {
            expected_millijoules: FUEL_CAPACITY_MILLIJOULES,
        },
        &powered.inventory,
        parked(assembly),
    )
    .unwrap();
    assert_eq!(emptied.inventory, powered.inventory);
    assert_eq!(
        emptied.effect,
        ServiceEffect::Discarded {
            lost_millijoules: FUEL_CAPACITY_MILLIJOULES
        }
    );
    assembly = replaced(&emptied);
    inventory = emptied.inventory;
    for mount in VehicleSlot::ALL.into_iter().rev() {
        let next = run(Remove { mount }, &inventory, parked(assembly)).unwrap();
        check_return(&inventory, &next, mount.part());
        assembly = replaced(&next);
        assert_eq!(assembly.durability(mount), None);
        inventory = next.inventory;
    }
    assert_eq!(assembly, VehicleAssembly::default());
    let recovered = run(RecoverFrame, &inventory, parked(assembly)).unwrap();
    assert_eq!(recovered.vehicle, VehicleChange::Recover);
    check_return(&inventory, &recovered, VehiclePart::Frame);
    assert_eq!(recovered.inventory.revision, kit.revision + 13);
    assert_eq!(recovered.inventory.len(), kit.len() - 1);
    assert!(!recovered
        .inventory
        .iter()
        .any(|entry| entry.item_id == COAL));
    for original in kit.iter().filter(|e| e.item_id != COAL) {
        assert!(recovered.inventory.iter().any(|entry| entry == original));
    }
}

#[test]
fn exact_sources_preserve_tools_legacy_keys_selection_and_other_stacks() {
    let mut inventory = bag(&[
        (0, FRAME, 2),
        (1, AXLE, 3),
        (8, "exa:old_supply", 4),
        (9, "legacy:exa:vehicle/axle", 1),
        (10, FRAME, 1),
        (35, AXLE, 2),
    ]);
    inventory.slots[2] = Some(hammer(3, 1));
    inventory.slots[3] = Some(hammer(4, 40));
    let placed = run(PlaceFrame { source: 10 }, &inventory, Placement).unwrap();
    check_debit(&inventory, &placed, 10, FRAME);
    let bare = parked(VehicleAssembly::default());
    let install = |source| Install {
        mount: RearAxle,
        source,
    };
    let next = run(install(35), &placed.inventory, bare).unwrap();
    check_debit(&placed.inventory, &next, 35, AXLE);
    assert_eq!(
        run(install(35), &next.inventory, parked(replaced(&next))),
        Err(Vehicle(VehicleError::AlreadyInstalled(RearAxle)))
    );
    for source in [0, 2, 8, 9] {
        assert_eq!(
            run(install(source), &inventory, bare),
            Err(Vehicle(VehicleError::WrongPart))
        );
    }
    assert_eq!(
        run(PlaceFrame { source: 1 }, &inventory, Placement),
        Err(Vehicle(VehicleError::WrongPart))
    );
    assert_eq!(
        run(PlaceFrame { source: 0 }, &inventory, bare),
        Err(ServiceError::WrongTarget)
    );
    assert_eq!(
        run(RecoverFrame, &inventory, Placement),
        Err(ServiceError::WrongTarget)
    );
    assert_eq!(
        run(install(35), &inventory, Placement),
        Err(ServiceError::WrongTarget)
    );
    assert_eq!(
        run(Remove { mount: FrontAxle }, &inventory, bare),
        Err(Vehicle(VehicleError::Missing(FrontAxle)))
    );
}

#[test]
fn empty_and_out_of_range_slots_never_fall_back_to_a_matching_stack() {
    let inventory = bag(&[(0, FRAME, 1), (1, AXLE, 1), (2, SCRAP, 1), (3, PLANK, 1)]);
    let mut assembly = engine(0);
    assembly.impact(Engine, 3000).unwrap();
    for (source, reason) in [
        (8, ServiceError::EmptySlot),
        (36, Inventory(CraftError::InvalidSlot)),
        (255, Inventory(CraftError::InvalidSlot)),
    ] {
        for (request, target) in [
            (PlaceFrame { source }, Placement),
            (
                Install {
                    mount: FrontAxle,
                    source,
                },
                parked(assembly),
            ),
            (
                Repair {
                    mount: Engine,
                    source,
                },
                parked(assembly),
            ),
            (LoadFuel { source }, parked(assembly)),
        ] {
            assert_eq!(run(request, &inventory, target), Err(reason));
        }
    }
}

#[test]
fn removal_and_recovery_require_room_but_merge_into_the_last_partial_stack() {
    for (request, target, part) in [
        (
            RecoverFrame,
            parked(VehicleAssembly::default()),
            VehiclePart::Frame,
        ),
        (
            Remove { mount: FrontAxle },
            parked(mounted(FrontAxle)),
            VehiclePart::Axle,
        ),
    ] {
        let mut inventory = bag(&[]);
        inventory.slots.fill(Some(stack("exa:stone", 64)));
        inventory.slots[35] = Some(stack(part.item_id(), 64));
        assert_eq!(
            run(request, &inventory, target),
            Err(Inventory(CraftError::NoSpace))
        );
        inventory.slots[35] = Some(stack(part.item_id(), 63));
        let next = run(request, &inventory, target).unwrap();
        check_return(&inventory, &next, part);
        assert_eq!(next.inventory.slots[35], Some(stack(part.item_id(), 64)));
    }
}

#[test]
fn repair_pays_one_exact_material_even_for_partial_wear_and_blocks_reinstall_exploits() {
    for mount in VehicleSlot::ALL {
        let (material, wrong) = match mount {
            Seat | CargoBox => (PLANK, SCRAP),
            FrontAxle | RearAxle | Engine => (SCRAP, PLANK),
        };
        let mut inventory = bag(&[
            (0, material, 5),
            (8, wrong, 3),
            (23, material, 3),
            (35, mount.part().item_id(), 1),
        ]);
        let mut assembly = mounted(mount);
        let repair = Repair { mount, source: 23 };
        assert_eq!(
            run(repair, &inventory, parked(assembly)),
            Err(Vehicle(VehicleError::Undamaged))
        );
        assembly.impact(mount, 12000).unwrap();
        assert_eq!(assembly.durability(mount), Some(0));
        assert_eq!(
            run(Repair { mount, source: 8 }, &inventory, parked(assembly)),
            Err(Vehicle(VehicleError::WrongMaterial))
        );
        assert_eq!(
            run(Install { mount, source: 35 }, &inventory, parked(assembly)),
            Err(Vehicle(VehicleError::AlreadyInstalled(mount)))
        );
        for (restored_points, remaining) in [(50, 50), (50, 100), (1, 100)] {
            if restored_points == 1 {
                assembly.impact(mount, 2001).unwrap();
            }
            assert_eq!(
                run(Remove { mount }, &inventory, parked(assembly)),
                Err(Vehicle(VehicleError::NeedsRepair(mount)))
            );
            let next = run(repair, &inventory, parked(assembly)).unwrap();
            check_debit(&inventory, &next, 23, material);
            assert_eq!(next.effect, ServiceEffect::Repaired { restored_points });
            assembly = replaced(&next);
            assert_eq!(assembly.durability(mount), Some(remaining));
            inventory = next.inventory;
        }
        assert_eq!(inventory.slots[23], None);
        let removed = run(Remove { mount }, &inventory, parked(assembly)).unwrap();
        check_return(&inventory, &removed, mount.part());
        assert_eq!(replaced(&removed), VehicleAssembly::default());
    }
}

#[test]
fn live_occupancy_motion_and_cargo_invalidate_prior_previews() {
    let inventory = bag(&[(0, AXLE, 1), (1, SCRAP, 1), (2, PLANK, 1)]);
    let mut worn = mounted(FrontAxle);
    worn.impact(FrontAxle, 3000).unwrap();
    for (request, assembly) in [
        (RecoverFrame, VehicleAssembly::default()),
        (
            Install {
                mount: FrontAxle,
                source: 0,
            },
            VehicleAssembly::default(),
        ),
        (Remove { mount: CargoBox }, mounted(CargoBox)),
        (
            Repair {
                mount: FrontAxle,
                source: 1,
            },
            worn,
        ),
        (LoadFuel { source: 2 }, engine(1)),
        (
            DiscardFuel {
                expected_millijoules: 1,
            },
            engine(1),
        ),
    ] {
        run(request, &inventory, parked(assembly)).unwrap();
        for (context, reason) in [
            (
                ServiceContext {
                    occupied: true,
                    ..PARKED
                },
                VehicleError::Occupied,
            ),
            (
                ServiceContext {
                    moving: true,
                    ..PARKED
                },
                VehicleError::Moving,
            ),
        ] {
            assert_eq!(
                run(request, &inventory, Existing { assembly, context }),
                Err(Vehicle(reason))
            );
        }
    }
    let loaded = Existing {
        assembly: mounted(CargoBox),
        context: ServiceContext {
            cargo_nonempty: true,
            ..PARKED
        },
    };
    assert_eq!(
        run(Remove { mount: CargoBox }, &inventory, loaded),
        Err(Vehicle(VehicleError::CargoNotEmpty))
    );
}

#[test]
fn fuel_credits_exactly_one_unit_or_rejects_even_a_one_millijoule_shortfall() {
    for (id, added_millijoules) in [
        (PLANK, 60_000_000),
        ("exa:wood", 240_000_000),
        ("exa:pine_wood", 240_000_000),
        ("exa:birch_wood", 240_000_000),
        (COAL, 960_000_000),
    ] {
        let inventory = bag(&[(0, id, 1), (35, id, 2)]);
        let request = LoadFuel { source: 35 };
        let start = FUEL_CAPACITY_MILLIJOULES - added_millijoules;
        let next = run(request, &inventory, parked(engine(start))).unwrap();
        check_debit(&inventory, &next, 35, id);
        assert_eq!(next.effect, ServiceEffect::Loaded { added_millijoules });
        assert_eq!(replaced(&next), engine(FUEL_CAPACITY_MILLIJOULES));
        for current in [start + 1, FUEL_CAPACITY_MILLIJOULES] {
            assert_eq!(
                run(request, &inventory, parked(engine(current))),
                Err(Vehicle(VehicleError::FuelCapacityExceeded))
            );
        }
    }
    let inventory = bag(&[(0, COAL, 1), (1, "legacy:exa:plank", 1), (2, SCRAP, 1)]);
    for source in [1, 2] {
        assert_eq!(
            run(LoadFuel { source }, &inventory, parked(engine(0))),
            Err(Vehicle(VehicleError::InvalidFuel))
        );
    }
    assert_eq!(
        run(
            LoadFuel { source: 0 },
            &inventory,
            parked(VehicleAssembly::default())
        ),
        Err(Vehicle(VehicleError::Missing(Engine)))
    );
}

#[test]
fn discard_requires_the_live_positive_balance_and_keeps_a_broken_engine_broken() {
    let inventory = bag(&[(0, PLANK, 2), (1, SCRAP, 1)]);
    let mut assembly = engine(0);
    for mount in [FrontAxle, RearAxle, Seat] {
        assembly.install(PARKED, mount, mount.part()).unwrap();
    }
    let loaded = run(LoadFuel { source: 0 }, &inventory, parked(assembly)).unwrap();
    let mut assembly = replaced(&loaded);
    let inventory = loaded.inventory;
    let remove = Remove { mount: Engine };
    assert_eq!(
        run(remove, &inventory, parked(assembly)),
        Err(Vehicle(VehicleError::FuelRemaining))
    );
    let old = DiscardFuel {
        expected_millijoules: 60_000_000,
    };
    let preview = run(old, &inventory, parked(assembly)).unwrap();
    assert_eq!(
        preview.effect,
        ServiceEffect::Discarded {
            lost_millijoules: 60_000_000
        }
    );
    assembly.consume_drive(12_345).unwrap();
    let remaining = 59_987_655;
    assert_eq!(assembly.fuel_millijoules(), remaining);
    assembly.impact(Engine, 12000).unwrap();
    assert_eq!(
        run(LoadFuel { source: 0 }, &inventory, parked(assembly)),
        Err(Vehicle(VehicleError::Broken(Engine)))
    );
    for stale in [
        old,
        DiscardFuel {
            expected_millijoules: 0,
        },
        DiscardFuel {
            expected_millijoules: remaining - 1,
        },
    ] {
        assert_eq!(
            run(stale, &inventory, parked(assembly)),
            Err(ServiceError::FuelConfirmationMismatch {
                actual_millijoules: remaining
            })
        );
    }
    let discard = DiscardFuel {
        expected_millijoules: remaining,
    };
    let next = run(discard, &inventory, parked(assembly)).unwrap();
    assert_eq!(
        next.effect,
        ServiceEffect::Discarded {
            lost_millijoules: remaining
        }
    );
    assert_eq!(next.item, ItemChange::Unchanged);
    assert_eq!(next.inventory, inventory);
    let empty = replaced(&next);
    assert_eq!(
        empty.fields(),
        AssemblyFields {
            fuel_millijoules: 0,
            ..assembly.fields()
        }
    );
    assert_eq!(empty.durability(Engine), Some(0));
    assert_eq!(
        run(discard, &inventory, parked(empty)),
        Err(ServiceError::EmptyFuel)
    );
    assert_eq!(
        run(remove, &inventory, parked(empty)),
        Err(Vehicle(VehicleError::NeedsRepair(Engine)))
    );
}

#[test]
fn stale_replays_fail_first_and_only_inventory_writes_need_revision_headroom() {
    let mut inventory = bag(&[(0, FRAME, 1)]);
    inventory.revision = i64::MAX as u64 - 1;
    let place = PlaceFrame { source: 0 };
    let last = run(place, &inventory, Placement).unwrap().inventory;
    assert_eq!(last.revision, i64::MAX as u64);
    let discard = DiscardFuel {
        expected_millijoules: 7,
    };
    for (request, target) in [
        (place, Placement),
        (RecoverFrame, parked(VehicleAssembly::default())),
        (discard, parked(engine(7))),
    ] {
        assert_eq!(
            request.apply(registry().unwrap(), &last, inventory.revision, target),
            Err(Inventory(CraftError::RevisionMismatch))
        );
    }
    inventory.revision = last.revision;
    assert_eq!(
        run(place, &inventory, Placement),
        Err(Inventory(CraftError::RevisionExhausted))
    );
    assert_eq!(
        run(RecoverFrame, &last, parked(VehicleAssembly::default())),
        Err(Inventory(CraftError::RevisionExhausted))
    );
    assert_eq!(
        run(discard, &last, parked(engine(7))).unwrap().inventory,
        last
    );
    inventory.revision = u64::MAX;
    assert_eq!(
        run(discard, &inventory, parked(engine(7))),
        Err(Inventory(CraftError::RevisionExhausted))
    );
}

#[test]
fn corrupt_bags_and_tool_instances_block_debits_returns_and_discard() {
    let mut valid = bag(&[
        (0, FRAME, 1),
        (8, "exa:old_supply", 3),
        (9, "legacy:exa:wood", 1),
    ]);
    valid.slots[10] = Some(hammer(1, 17));
    let operations = [
        (PlaceFrame { source: 0 }, Placement),
        (RecoverFrame, parked(VehicleAssembly::default())),
        (
            DiscardFuel {
                expected_millijoules: 1,
            },
            parked(engine(1)),
        ),
    ];
    for (request, target) in operations {
        run(request, &valid, target).unwrap();
        let reject = |inventory: &PlayerInventory, error| {
            assert_eq!(run(request, inventory, target), Err(Inventory(error)));
        };
        let mut malformed = valid.clone();
        malformed.selected = 9;
        reject(&malformed, CraftError::InvalidInventory);
        malformed.selected = 8;
        malformed.slots.push(Some(stack(FRAME, 1)));
        reject(&malformed, CraftError::InvalidInventory);
        malformed.slots.truncate(35);
        reject(&malformed, CraftError::InvalidInventory);
        for (entry, reason) in [
            (stack(PLANK, 0), CraftError::InvalidInventory),
            (stack(AXLE, 65), CraftError::InvalidInventory),
            (
                stack("exa:vehicle/unknown", 1),
                CraftError::InvalidInventory,
            ),
            (stack(HAMMER, 1), CraftError::InvalidInstance),
            (hammer(0, 1), CraftError::InvalidInstance),
            (hammer(2, 0), CraftError::InvalidDurability),
            (hammer(2, 41), CraftError::InvalidDurability),
            (hammer(1, 19), CraftError::DuplicateUuid),
            (
                InventoryEntry {
                    item_id: FRAME.into(),
                    ..hammer(3, 9)
                },
                CraftError::InvalidInstance,
            ),
        ] {
            let mut corrupt = valid.clone();
            corrupt.slots[35] = Some(entry);
            reject(&corrupt, reason);
        }
    }
}
