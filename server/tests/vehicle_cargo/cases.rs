use exa_model::vehicle::{VehicleSlot, CARGO_SLOTS};
use exa_protocol::{
    InventoryEntry, ItemInstance, PlayerInput, PlayerInventory, AIR, CROWBAR, DRINK, GRAVEL,
    INVENTORY_SLOTS, ITEM_STACK_LIMIT, RATION,
};
use exa_server::{
    items::registry,
    voxel::fleet::{Change, Fleet, FleetError, Vehicle, VehicleId, MAX_REVISION},
};
use exa_simulation::{
    grid::Grid,
    vehicle::{
        cargo::{
            preview, CargoCandidate, CargoError, CargoRequest, CargoView, Direction, Transfer,
        },
        drive, Blocked, Neighborhood, VehiclePose,
    },
};

fn stack(id: &str, quantity: u32) -> InventoryEntry {
    InventoryEntry {
        item_id: id.into(),
        quantity,
        instance: None,
    }
}

fn tool(byte: u8, durability: u32) -> InventoryEntry {
    InventoryEntry {
        instance: Some(ItemInstance {
            uuid: [byte; 16],
            durability,
        }),
        ..stack(CROWBAR, 1)
    }
}

fn deposit(from: u8) -> Direction {
    Direction::Deposit { from }
}

fn withdraw(target: Option<u8>) -> Direction {
    Direction::Withdraw { target }
}

struct Rig {
    map: Grid,
    fleet: Fleet,
    id: VehicleId,
}

impl Rig {
    fn new() -> Self {
        let mut map = Grid::unknown();
        let mut blocks = [AIR; 4096];
        blocks[3 * 256..4 * 256].fill(GRAVEL);
        assert!(map.apply_chunk([0, 0, 0], &blocks));
        let mut fleet = Fleet::default();
        let pose = VehiclePose::new([8., 4., 8.], 0.).unwrap();
        let id = fleet.create(pose, &map, &[]).unwrap();
        let mut rig = Self { map, fleet, id };
        for slot in VehicleSlot::ALL {
            let mut assembly = rig.row().assembly;
            assembly
                .install(rig.row().service_context(), slot, slot.part())
                .unwrap();
            rig.change(Change::Service(assembly));
        }
        rig
    }

    fn row(&self) -> &Vehicle {
        self.fleet.get(self.id).unwrap()
    }

    fn change(&mut self, change: Change) {
        let revision = self.row().revision;
        self.fleet
            .replace(self.id, revision, change, &self.map, &[])
            .unwrap();
    }

    fn view(&self) -> CargoView<'_> {
        let row = self.row();
        let context = row.service_context();
        CargoView {
            revision: row.revision,
            assembly: row.assembly,
            occupied: context.occupied,
            moving: context.moving,
            slots: &row.cargo,
        }
    }

    fn request(
        &self,
        bag: &PlayerInventory,
        direction: Direction,
        cargo_slot: u8,
        quantity: u32,
    ) -> CargoRequest {
        CargoRequest {
            inventory_revision: bag.revision,
            vehicle_revision: self.row().revision,
            direction,
            cargo_slot,
            quantity,
        }
    }

    fn plan(&self, bag: &PlayerInventory, req: CargoRequest) -> Result<CargoCandidate, CargoError> {
        preview(registry().unwrap(), bag, self.view(), req)
    }

    // Test-only bridge. Hold the same bag exclusively from recomputation
    // through publication. The stale-vehicle test interleaves another actor
    // only on Fleet so replace must still reject the losing proposal.
    fn publish(
        &mut self,
        bag: &mut PlayerInventory,
        req: CargoRequest,
        plan: CargoCandidate,
        actors: &[[f32; 3]],
    ) -> Result<(), FleetError> {
        assert_eq!(req.inventory_revision, bag.revision);
        assert_eq!(plan.inventory.revision, bag.revision + 1);
        assert_eq!(plan.inventory.selected, bag.selected);
        assert_eq!(plan.inventory.slots.len(), 36);
        let slot = plan.cargo_slot;
        assert_eq!(slot, usize::from(req.cargo_slot));
        let mut expected = self.row().cargo.clone();
        expected[slot] = plan.cargo_after;
        let (change, withdrawn) = match plan.transfer {
            Transfer::Deposit(item) => {
                assert!(matches!(req.direction, Direction::Deposit { .. }));
                assert_eq!(item.quantity, req.quantity);
                (Change::Deposit { slot, item }, None)
            }
            Transfer::Withdraw(item) => {
                assert!(matches!(req.direction, Direction::Withdraw { .. }));
                assert_eq!(item.quantity, req.quantity);
                (
                    Change::Withdraw {
                        slot,
                        quantity: item.quantity,
                    },
                    Some(item),
                )
            }
        };
        let receipt =
            self.fleet
                .replace(self.id, req.vehicle_revision, change, &self.map, actors)?;
        *bag = plan.inventory;

        // Audit both published sides. No post-replace rejection path.
        assert_eq!(receipt.withdrawn, withdrawn);
        assert_eq!(receipt.revision, req.vehicle_revision + 1);
        assert_eq!(receipt.revision, plan.next_vehicle_revision);
        assert_eq!(self.row().revision, receipt.revision);
        assert_eq!(self.row().cargo, expected);
        Ok(())
    }

    fn apply(&mut self, bag: &mut PlayerInventory, direction: Direction, slot: u8, n: u32) {
        let req = self.request(bag, direction, slot, n);
        let candidate = self.plan(bag, req).unwrap();
        self.publish(bag, req, candidate, &[]).unwrap();
    }

    fn reject(
        &self,
        bag: &PlayerInventory,
        direction: Direction,
        slot: u8,
        n: u32,
        error: CargoError,
    ) {
        let req = self.request(bag, direction, slot, n);
        let before = (bag.clone(), self.fleet.snapshot());
        assert_eq!(self.plan(bag, req), Err(error));
        assert_eq!((bag, self.fleet.snapshot()), (&before.0, before.1));
    }
}

#[test]
fn water_and_worn_tool_change_hands_through_parked_snapshot() {
    let mut rig = Rig::new();
    let mut a = PlayerInventory {
        selected: 8,
        ..Default::default()
    };
    a.slots[8] = Some(stack(DRINK, 21));
    a.slots[35] = Some(tool(7, 13));
    let start = rig.row().revision;
    rig.apply(&mut a, deposit(8), 7, 9);
    rig.apply(&mut a, deposit(8), 7, 3);
    rig.apply(&mut a, deposit(35), 0, 1);
    assert_eq!(a.slots[8], Some(stack(DRINK, 9)));
    assert_eq!((a.len(), a.revision, a.selected), (1, 3, 8));
    assert_eq!(rig.fleet.tool_owner(&[7; 16]), Some(rig.id));
    let saved = rig.fleet.snapshot();
    rig.fleet = Fleet::restore(saved.clone(), &rig.map, |uuid| {
        a.iter()
            .any(|i| i.instance.is_some_and(|t| &t.uuid == uuid))
    })
    .unwrap();
    assert_eq!(rig.fleet.snapshot(), saved);
    assert_eq!(rig.row().revision, start + 3);
    assert_eq!(rig.row().cargo.len(), 9);
    assert_eq!(rig.row().cargo[7], Some(stack(DRINK, 12)));
    assert_eq!(rig.row().cargo[0], Some(tool(7, 13)));
    assert_eq!(rig.fleet.tool_owner(&[7; 16]), Some(rig.id));

    let mut b = PlayerInventory {
        selected: 2,
        revision: 10,
        ..Default::default()
    };
    b.slots[30] = Some(stack(DRINK, 62));
    rig.apply(&mut b, withdraw(None), 7, 8);
    assert_eq!(b.slots[30], Some(stack(DRINK, 64)));
    assert_eq!(b.slots[0], Some(stack(DRINK, 6)));
    assert_eq!(rig.row().cargo[7], Some(stack(DRINK, 4)));
    rig.apply(&mut b, withdraw(Some(35)), 0, 1);
    rig.apply(&mut b, withdraw(Some(0)), 7, 4);
    assert_eq!(b.slots[35], Some(tool(7, 13)));
    assert_eq!(b.slots[0], Some(stack(DRINK, 10)));
    assert_eq!((b.len(), b.revision, b.selected), (3, 13, 2));
    assert_eq!(rig.fleet.tool_owner(&[7; 16]), None);
    assert!(rig.row().cargo.iter().all(Option::is_none));
    assert_eq!(rig.row().revision, start + 6);
    let water = a
        .iter()
        .chain(b.iter())
        .filter(|i| i.item_id == DRINK)
        .map(|i| i.quantity)
        .sum::<u32>();
    assert_eq!(water, 21 + 62);
}

#[test]
fn sources_and_destinations_are_exact_even_with_spare_slots() {
    use CargoError::*;
    let mut rig = Rig::new();
    let mut bag = PlayerInventory::default();
    bag.slots[0] = Some(stack(DRINK, 64));
    bag.slots[1] = Some(stack(DRINK, 3));
    bag.slots[2] = Some(stack(RATION, 1));
    rig.apply(&mut bag, deposit(0), 8, 63);
    rig.apply(&mut bag, deposit(1), 4, 1);
    assert_eq!(bag.slots[0], Some(stack(DRINK, 1)));
    assert_eq!(bag.slots[1], Some(stack(DRINK, 2)));
    assert_eq!(rig.row().cargo[4], Some(stack(DRINK, 1)));
    rig.reject(&bag, deposit(0), 3, 2, InsufficientQuantity);
    rig.reject(&bag, withdraw(None), 4, 2, InsufficientQuantity);
    rig.reject(&bag, deposit(1), 8, 2, CargoSlotFull);
    rig.reject(&bag, deposit(2), 4, 1, IncompatibleTarget);
    rig.reject(&bag, withdraw(Some(2)), 8, 1, IncompatibleTarget);
    rig.reject(&bag, withdraw(Some(1)), 8, 63, InventorySlotFull);
    rig.reject(&bag, deposit(3), 1, 1, EmptySource);
    rig.reject(&bag, withdraw(None), 3, 1, EmptySource);
    rig.apply(&mut bag, withdraw(Some(35)), 8, 2);
    assert_eq!(bag.slots[35], Some(stack(DRINK, 2)));
    assert_eq!(bag.slots[0], Some(stack(DRINK, 1)));
    assert_eq!(rig.row().cargo[8], Some(stack(DRINK, 61)));
}

#[test]
fn full_box_and_bag_refuse_partial_insertion() {
    let mut rig = Rig::new();
    let mut bag = PlayerInventory::default();
    bag.slots.fill(Some(stack(DRINK, ITEM_STACK_LIMIT)));
    for i in 0..9 {
        rig.apply(&mut bag, deposit(i), i, ITEM_STACK_LIMIT);
    }
    rig.reject(&bag, deposit(9), 8, 1, CargoError::CargoSlotFull);
    bag.slots[..9].fill(Some(stack(RATION, 64)));
    rig.reject(&bag, withdraw(None), 8, 1, CargoError::InventoryFull);
    bag.slots[32] = Some(stack(DRINK, 62));
    bag.slots[20] = Some(stack(DRINK, 63));
    rig.reject(&bag, withdraw(None), 8, 4, CargoError::InventoryFull);
    rig.apply(&mut bag, withdraw(None), 8, 3);
    assert_eq!(rig.row().cargo[8], Some(stack(DRINK, 61)));
    assert_eq!(bag.slots[32], Some(stack(DRINK, 64)));
    assert_eq!(bag.slots[20], Some(stack(DRINK, 64)));
}

#[test]
fn bad_indices_and_quantity_extremes_never_wrap() {
    use CargoError::*;
    let mut rig = Rig::new();
    let mut bag = PlayerInventory::default();
    bag.slots[35] = Some(stack(DRINK, 64));
    rig.apply(&mut bag, deposit(35), 8, 32);
    for direction in [deposit(35), withdraw(None)] {
        for quantity in [0, ITEM_STACK_LIMIT + 1, u32::MAX] {
            rig.reject(&bag, direction, 8, quantity, InvalidQuantity);
        }
        for slot in [9, u8::MAX] {
            rig.reject(&bag, direction, slot, 1, InvalidCargoSlot);
        }
    }
    for slot in [36, u8::MAX] {
        rig.reject(&bag, deposit(slot), 8, 1, InvalidInventorySlot);
        rig.reject(&bag, withdraw(Some(slot)), 8, 1, InvalidInventorySlot);
    }
}

#[test]
fn absent_box_denies_both_directions_and_broken_box_allows_only_retrieval() {
    let mut rig = Rig::new();
    let mut bag = PlayerInventory::default();
    bag.slots[0] = Some(stack(DRINK, 5));
    let mut assembly = rig.row().assembly;
    let slot = VehicleSlot::CargoBox;
    let part = assembly.remove(rig.row().service_context(), slot).unwrap();
    rig.change(Change::Service(assembly));
    for direction in [deposit(0), withdraw(None)] {
        rig.reject(&bag, direction, 2, 1, CargoError::MissingBox);
    }
    assembly
        .install(rig.row().service_context(), slot, part)
        .unwrap();
    rig.change(Change::Service(assembly));
    rig.apply(&mut bag, deposit(0), 2, 4);
    assembly.impact(slot, 12_000).unwrap();
    rig.change(Change::Service(assembly));
    for index in [2, 8] {
        rig.reject(&bag, deposit(0), index, 1, CargoError::BrokenBox);
    }
    rig.apply(&mut bag, withdraw(None), 2, 4);
    assert_eq!(bag.slots[0], Some(stack(DRINK, 5)));
    assert_eq!(rig.row().assembly.durability(slot), Some(0));
}

#[test]
fn boarding_and_motion_each_block_transfers() {
    let mut rig = Rig::new();
    let mut bag = PlayerInventory::default();
    bag.slots[0] = Some(stack(DRINK, 2));
    rig.apply(&mut bag, deposit(0), 0, 1);
    rig.change(Change::Board(17));
    assert!(!rig.view().moving);
    for direction in [deposit(0), withdraw(None)] {
        rig.reject(&bag, direction, 0, 1, CargoError::Occupied);
    }
    let near = Neighborhood {
        map: &rig.map,
        actors: &[],
        vehicles: &[],
    };
    let input = PlayerInput {
        forward: 1.,
        ..Default::default()
    };
    let step = drive::step(&near, rig.row().state, rig.row().assembly, input).unwrap();
    rig.change(Change::Drive { driver: 17, step });
    assert!(rig.view().moving);
    for direction in [deposit(0), withdraw(None)] {
        rig.reject(&bag, direction, 0, 1, CargoError::Occupied);
        // Even a client snapshot with a missing driver must fail closed.
        let moving = CargoView {
            occupied: false,
            ..rig.view()
        };
        let req = rig.request(&bag, direction, 0, 1);
        assert_eq!(
            preview(registry().unwrap(), &bag, moving, req),
            Err(CargoError::Moving)
        );
    }
    rig.change(Change::Leave(17));
    rig.apply(&mut bag, withdraw(None), 0, 1);
}

#[test]
fn revisions_are_independent_and_stop_exactly_at_the_signed_limit() {
    use CargoError::*;
    let mut rig = Rig::new();
    let mut bag = PlayerInventory::default();
    bag.slots[0] = Some(stack(DRINK, 3));
    let req = rig.request(&bag, deposit(0), 0, 1);
    assert_eq!(
        rig.plan(
            &bag,
            CargoRequest {
                inventory_revision: 1,
                ..req
            }
        ),
        Err(StaleInventory)
    );
    assert_eq!(
        rig.plan(
            &bag,
            CargoRequest {
                vehicle_revision: 1,
                ..req
            }
        ),
        Err(StaleVehicle)
    );
    for rev in [0, MAX_REVISION, u64::MAX] {
        let view = CargoView {
            revision: rev,
            ..rig.view()
        };
        let request = CargoRequest {
            vehicle_revision: rev,
            ..req
        };
        let error = if rev == 0 {
            InvalidVehicleRevision
        } else {
            VehicleRevisionExhausted
        };
        assert_eq!(
            preview(registry().unwrap(), &bag, view, request),
            Err(error)
        );
    }
    for rev in [MAX_REVISION, u64::MAX] {
        bag.revision = rev;
        rig.reject(&bag, deposit(0), 0, 1, InventoryRevisionExhausted);
    }
    let mut saved = rig.fleet.snapshot();
    saved.vehicles[0].revision = MAX_REVISION - 1;
    rig.fleet = Fleet::restore(saved, &rig.map, |_| false).unwrap();
    bag.revision = MAX_REVISION - 1;
    rig.apply(&mut bag, deposit(0), 0, 1);
    assert_eq!(
        (bag.revision, rig.row().revision),
        (MAX_REVISION, MAX_REVISION)
    );
    rig.reject(
        &PlayerInventory::default(),
        withdraw(None),
        0,
        1,
        VehicleRevisionExhausted,
    );
}

#[test]
fn legal_old_keys_and_registered_vehicle_parts_round_trip_unchanged() {
    let mut rig = Rig::new();
    let mut bag = PlayerInventory::default();
    for (index, id) in [
        (0, "legacy:exa:crowbar"),
        (1, "exa:old_key"),
        (2, "exa:vehicle/axle"),
    ] {
        let item = stack(id, 7);
        bag.slots[0] = Some(item.clone());
        rig.apply(&mut bag, deposit(0), index, 7);
        assert_eq!(rig.row().cargo[usize::from(index)], Some(item.clone()));
        assert!(bag.is_empty());
        rig.apply(&mut bag, withdraw(Some(index + 10)), index, 7);
        assert_eq!(bag.slots[usize::from(index + 10)].take(), Some(item));
    }
}

#[test]
fn malformed_snapshots_and_invalid_unrelated_items_block_the_whole_exchange() {
    use CargoError::*;
    let rig = Rig::new();
    let mut bag = PlayerInventory::default();
    bag.slots[1] = Some(stack(DRINK, 2));
    let req = rig.request(&bag, deposit(1), 0, 1);
    for len in [INVENTORY_SLOTS - 1, INVENTORY_SLOTS + 1] {
        let mut bad = bag.clone();
        bad.slots.resize(len, None);
        rig.reject(&bad, deposit(1), 0, 1, InvalidInventory);
    }
    bag.selected = 9;
    rig.reject(&bag, deposit(1), 0, 1, InvalidInventory);
    bag.selected = 0;
    let check_cargo = |slots: &[Option<InventoryEntry>]| {
        let view = CargoView {
            slots,
            ..rig.view()
        };
        assert_eq!(
            preview(registry().unwrap(), &bag, view, req),
            Err(InvalidCargo)
        );
    };
    for len in [CARGO_SLOTS - 1, CARGO_SLOTS + 1] {
        check_cargo(&vec![None; len]);
    }
    for item in [
        stack("legacy:", 1),
        stack("exa:vehicle/unknown", 1),
        stack(DRINK, 0),
        stack(DRINK, 65),
        stack(DRINK, u32::MAX),
        stack(CROWBAR, 1),
        tool(0, 2),
        tool(1, 0),
        tool(1, 61),
        InventoryEntry {
            quantity: 2,
            ..tool(1, 4)
        },
        InventoryEntry {
            item_id: DRINK.into(),
            ..tool(1, 4)
        },
        InventoryEntry {
            item_id: "legacy:exa:crowbar".into(),
            ..tool(1, 4)
        },
    ] {
        let mut bad = bag.clone();
        bad.slots[35] = Some(item.clone());
        rig.reject(&bad, deposit(1), 0, 1, InvalidInventory);
        let mut slots = rig.row().cargo.clone();
        slots[8] = Some(item);
        check_cargo(&slots);
    }
}

#[test]
fn tool_uuids_are_unique_across_all_slots_and_tools_never_merge() {
    use CargoError::*;
    let mut rig = Rig::new();
    let mut bag = PlayerInventory::default();
    bag.slots[0] = Some(tool(1, 11));
    bag.slots[1] = Some(tool(2, 33));
    bag.slots[4] = Some(stack(DRINK, 1));
    bag.slots[35] = Some(tool(1, 3));
    rig.reject(&bag, deposit(4), 7, 1, DuplicateUuid);
    bag.slots[35] = None;
    rig.apply(&mut bag, deposit(0), 0, 1);
    rig.reject(&bag, deposit(1), 0, 1, IncompatibleTarget);
    rig.reject(&bag, withdraw(Some(1)), 0, 1, IncompatibleTarget);
    rig.reject(&bag, withdraw(None), 0, 2, InsufficientQuantity);
    bag.slots[35] = Some(tool(1, 12));
    rig.reject(&bag, deposit(4), 7, 1, DuplicateUuid);
    rig.reject(&bag, withdraw(None), 0, 1, DuplicateUuid);
    bag.slots[35] = None;
    let mut slots = rig.row().cargo.clone();
    slots[8] = Some(tool(1, 4));
    let view = CargoView {
        slots: &slots,
        ..rig.view()
    };
    let req = rig.request(&bag, deposit(4), 7, 1);
    assert_eq!(
        preview(registry().unwrap(), &bag, view, req),
        Err(DuplicateUuid)
    );
    rig.apply(&mut bag, withdraw(None), 0, 1);
    assert_eq!(bag.slots[0], Some(tool(1, 11)));
    assert_eq!(bag.slots[1], Some(tool(2, 33)));
}

#[test]
fn stale_rival_and_replayed_requests_cannot_take_the_same_tool_twice() {
    let mut rig = Rig::new();
    let mut owner = PlayerInventory::default();
    owner.slots[3] = Some(tool(3, 5));
    rig.apply(&mut owner, deposit(3), 6, 1);
    let mut a = PlayerInventory::default();
    let mut b = PlayerInventory::default();
    let req = rig.request(&a, withdraw(Some(8)), 6, 1);
    let first = rig.plan(&a, req).unwrap();
    let rival = rig.plan(&b, req).unwrap();
    rig.publish(&mut a, req, first, &[]).unwrap();
    let committed = rig.fleet.snapshot();
    assert_eq!(rig.plan(&a, req), Err(CargoError::StaleInventory));
    assert_eq!(rig.plan(&b, req), Err(CargoError::StaleVehicle));
    assert_eq!(rig.publish(&mut b, req, rival, &[]), Err(FleetError::Stale));
    assert_eq!(rig.fleet.snapshot(), committed);
    assert_eq!(rig.fleet.tool_owner(&[3; 16]), None);
    assert_eq!(a.slots[8], Some(tool(3, 5)));
    assert_eq!((a.len(), a.revision), (1, 1));
    assert_eq!(b, PlayerInventory::default());
}

#[test]
fn late_occupancy_failure_keeps_both_owners_in_both_directions() {
    let mut rig = Rig::new();
    let mut bag = PlayerInventory::default();
    bag.slots[0] = Some(tool(9, 12));
    for direction in [deposit(0), withdraw(Some(0))] {
        let req = rig.request(&bag, direction, 5, 1);
        let plan = rig.plan(&bag, req).unwrap();
        let original = bag.clone();
        let before = rig.fleet.snapshot();
        let owner = rig.fleet.tool_owner(&[9; 16]);
        let actors = [rig.row().state.pose.position()];
        assert_eq!(
            rig.publish(&mut bag, req, plan, &actors),
            Err(FleetError::Blocked(Blocked::Actor))
        );
        assert_eq!(bag, original);
        assert_eq!(rig.fleet.snapshot(), before);
        assert_eq!(rig.fleet.tool_owner(&[9; 16]), owner);
        rig.apply(&mut bag, direction, 5, 1);
        assert_ne!(rig.fleet.tool_owner(&[9; 16]), owner);
    }
    assert_eq!(bag.slots[0], Some(tool(9, 12)));
    assert_eq!(bag.revision, 2);
}

#[test]
fn unloaded_road_vetoes_a_prepared_partial_withdrawal() {
    let mut rig = Rig::new();
    let mut bag = PlayerInventory::default();
    bag.slots[8] = Some(stack(DRINK, 8));
    rig.apply(&mut bag, deposit(8), 3, 5);
    let req = rig.request(&bag, withdraw(None), 3, 2);
    let plan = rig.plan(&bag, req).unwrap();
    let before = rig.fleet.snapshot();
    let original = bag.clone();
    rig.map.unload_column([0, 0]);
    assert_eq!(
        rig.publish(&mut bag, req, plan, &[]),
        Err(FleetError::Blocked(Blocked::Unknown))
    );
    assert_eq!(bag, original);
    assert_eq!(rig.fleet.snapshot(), before);
}

#[test]
fn conflicting_tool_in_another_vehicle_vetoes_a_locally_valid_plan() {
    let mut rig = Rig::new();
    let pose = VehiclePose::new([4., 4., 8.], 0.).unwrap();
    let other = rig.fleet.create(pose, &rig.map, &[]).unwrap();
    let row = rig.fleet.get(other).unwrap();
    let mut assembly = row.assembly;
    let slot = VehicleSlot::CargoBox;
    assembly
        .install(row.service_context(), slot, slot.part())
        .unwrap();
    let receipt = rig
        .fleet
        .replace(
            other,
            row.revision,
            Change::Service(assembly),
            &rig.map,
            &[],
        )
        .unwrap();
    let change = Change::Deposit {
        slot: 0,
        item: tool(6, 5),
    };
    rig.fleet
        .replace(other, receipt.revision, change, &rig.map, &[])
        .unwrap();

    // Inject corrupt external ownership, normally rejected by the world.
    let mut bag = PlayerInventory::default();
    bag.slots[0] = Some(tool(6, 11));
    let req = rig.request(&bag, deposit(0), 8, 1);
    let plan = rig.plan(&bag, req).unwrap();
    let original = bag.clone();
    let before = rig.fleet.snapshot();
    assert_eq!(
        rig.publish(&mut bag, req, plan, &[]),
        Err(FleetError::DuplicateTool)
    );
    assert_eq!(bag, original);
    assert_eq!(rig.fleet.snapshot(), before);
    assert_eq!(rig.fleet.tool_owner(&[6; 16]), Some(other));
}
