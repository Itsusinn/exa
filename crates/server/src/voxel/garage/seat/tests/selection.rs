//! Registered only once Session tracks explicit inspection. The earlier
//! Board/Leave reproductions must also compile against the original entry.
use super::*;
use exa_model::vehicle::VehiclePart;
use exa_protocol::vehicle::VehicleOperation;

fn operation(w: &VoxelWorld, target: VehicleTarget, operation: VehicleOperation) -> VehicleRequest {
    request(
        w,
        1,
        VehicleAction::Operate {
            target,
            inventory_revision: w.players[&1].character.inventory.revision,
            operation,
        },
    )
}

fn count(w: &VoxelWorld, part: VehiclePart) -> u32 {
    w.players[&1]
        .character
        .inventory
        .iter()
        .filter(|item| item.item_id == part.item_id())
        .map(|item| item.quantity)
        .sum()
}

#[test]
fn recovering_inspected_frame_revokes_selection_and_returns_it_once() {
    let (mut w, _rx) = world();
    w.frontier.fleet = fleet::Fleet::default();
    let pose = VehiclePose::new(PARK, 0.).unwrap();
    let id = w.frontier.fleet.create(pose, &w.terrain, &[DOOR]).unwrap();
    inspect(&mut w, 1);
    assert_eq!(w.players[&1].actions.garage.selected, Some(id));
    assert!(w.players[&1].actions.garage.inspected);
    let before = w.players[&1].character.inventory.revision;
    assert_eq!(count(&w, VehiclePart::Frame), 0);
    let req = operation(&w, target(&w), VehicleOperation::RecoverFrame);
    w.vehicle_command(1, req);
    let reply = w.vehicle_result(1).unwrap().clone();
    assert!(reply.valid() && reply.success, "{reply:?}");
    assert_eq!(
        (reply.request_id, reply.id, reply.revision),
        (req.request_id, Some(id.get()), None)
    );
    assert!(w.frontier.fleet.get(id).is_none());
    assert_eq!(w.frontier.fleet.all().len(), 0);
    assert!(w.take_survival_dirty());
    let p = &w.players[&1];
    assert_eq!(p.actions.edit_after, w.tick + 6);
    assert_eq!(p.character.inventory.revision, before + 1);
    assert_eq!(count(&w, VehiclePart::Frame), 1);
    let returned = p.character.inventory.clone();
    // Read the post-commit state directly, before any cargo refresh or replay.
    let selection = (p.actions.garage.selected, p.actions.garage.inspected);
    let deadline = p.actions.edit_after;
    w.tick = deadline;
    w.vehicle_command(1, req);
    assert_eq!(w.vehicle_result(1), Some(&reply));
    assert_eq!(w.players[&1].character.inventory, returned);
    assert_eq!(count(&w, VehiclePart::Frame), 1);
    assert_eq!(w.players[&1].actions.edit_after, deadline);
    assert!(!w.take_survival_dirty());
    assert_eq!(selection, (None, false));
}

#[test]
fn same_car_keeps_inspection_through_rejection_and_committed_service() {
    let (mut w, _rx) = world();
    inspect(&mut w, 1);
    let denied = operation(&w, target(&w), VehicleOperation::RecoverFrame);
    reject(&mut w, denied);
    assert!(w.players[&1].actions.garage.inspected);
    let old = target(&w);
    let req = operation(
        &w,
        old,
        VehicleOperation::Remove {
            mount: VehicleSlot::CargoBox,
        },
    );
    w.vehicle_command(1, req);
    let reply = w.vehicle_result(1).unwrap();
    assert!(reply.success && reply.valid(), "{reply:?}");
    assert_eq!(reply.revision, Some(old.revision + 1));
    assert_eq!(car(&w).assembly.durability(VehicleSlot::CargoBox), None);
    assert_eq!(count(&w, VehiclePart::CargoBox), 1);
    assert_eq!(w.players[&1].actions.garage.selected, Some(car(&w).id));
    assert!(w.players[&1].actions.garage.inspected);
    w.tick += 6;
    let enter = board(&w);
    switch(&mut w, enter);
    assert!(!w.players[&1].actions.garage.inspected);
}

#[test]
fn placing_and_finishing_a_second_vehicle_requires_fresh_inspection() {
    let (mut w, _rx) = world();
    inspect(&mut w, 1);
    assert!(w.players[&1].actions.garage.inspected);
    let first = target(&w);
    let p = w.players.get_mut(&1).unwrap();
    p.character.body.position = [41.5, 7., 33.5];
    let mounts = [
        VehicleSlot::FrontAxle,
        VehicleSlot::RearAxle,
        VehicleSlot::Seat,
    ];
    let parts = std::iter::once(VehiclePart::Frame).chain(mounts.map(VehicleSlot::part));
    for (i, part) in parts.enumerate() {
        p.character.inventory.slots[9 + i] = Some(InventoryEntry {
            item_id: part.item_id().into(),
            quantity: 1,
            instance: None,
        });
    }
    let mut place = request(
        &w,
        1,
        VehicleAction::PlaceFrame {
            ground: [41, 6, 30],
            source: 9,
            inventory_revision: w.players[&1].character.inventory.revision,
        },
    );
    place.pitch = -(exa_simulation::EYE_HEIGHT / 3.).atan();
    w.vehicle_command(1, place);
    let second = VehicleId::new(2).unwrap();
    let reply = w.vehicle_result(1).unwrap();
    assert!(reply.success && reply.valid(), "{reply:?}");
    assert_eq!((reply.id, reply.revision), (Some(second.get()), Some(1)));
    assert_eq!(w.players[&1].actions.garage.selected, Some(second));
    assert!(!w.players[&1].actions.garage.inspected);
    for (i, mount) in mounts.into_iter().enumerate() {
        w.tick += 6;
        let current = w.vehicle_cargo(1).unwrap().target;
        assert_eq!(current.id, second.get());
        let req = operation(
            &w,
            current,
            VehicleOperation::Install {
                mount,
                source: 10 + i as u8,
            },
        );
        w.vehicle_command(1, req);
        let reply = w.vehicle_result(1).unwrap();
        assert!(reply.success && reply.valid(), "{reply:?}");
        assert_eq!(reply.revision, Some(current.revision + 1));
        assert!(!w.players[&1].actions.garage.inspected);
    }
    w.tick += 6;
    w.players.get_mut(&1).unwrap().character.body.position = [41.5, 7., 32.2];
    let current = w.vehicle_cargo(1).unwrap().target;
    let action = VehicleAction::Board { target: current };
    let denied = request(&w, 1, action);
    reject(&mut w, denied);
    assert_eq!(w.players[&1].actions.garage.selected, Some(second));
    assert!(!w.players[&1].actions.garage.inspected);
    let look = request(&w, 1, VehicleAction::Inspect { id: second.get() });
    w.vehicle_command(1, look);
    assert!(w.players[&1].actions.garage.inspected);
    let enter = request(&w, 1, action);
    w.vehicle_command(1, enter);
    let reply = w.vehicle_result(1).unwrap();
    assert!(reply.success && reply.valid(), "{reply:?}");
    assert_eq!(reply.request_id, enter.request_id);
    let row = w.frontier.fleet.driven_by(1).unwrap();
    assert_eq!(
        (row.id, row.driver, row.revision),
        (second, Some(1), current.revision + 1)
    );
    assert_eq!(
        w.players[&1].character.body.position,
        row.state.pose.driver_feet()
    );
    assert_eq!(target(&w), first);
    assert_eq!(car(&w).driver, None);
}
