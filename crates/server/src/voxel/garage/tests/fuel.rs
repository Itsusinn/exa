use super::*;

#[test]
fn blocked_load_and_discard_commit_once_only_after_a_new_request() {
    let (mut w, _a) = world();
    assemble(&mut w);
    inspect(&mut w, 1, true);
    let _b = login(&mut w, 2, B);
    let fuel = exa_model::utility::fuel_millijoules("exa:plank").unwrap();
    w.take_survival_dirty();

    for (op, tank, discarded, bag_increment) in [
        (LoadFuel { source: 15 }, fuel, 0, 1),
        (
            DiscardFuel {
                expected_millijoules: fuel,
            },
            0,
            fuel,
            0,
        ),
    ] {
        let revision = vehicle(&w).revision;
        let bag_revision = w.players[&1].character.inventory.revision;
        let ledger = w.frontier.energy;
        // The side overlap is visible only to the final footprint check.
        w.players.get_mut(&2).unwrap().character.body.position = [38.25, 7., 30.5];
        let failed = operate(&mut w, 1, op, false);
        let reply = w.vehicle_result(1).unwrap().clone();
        assert_eq!(reply.message, "车身被阻挡或支承不足，更新失败。");
        assert_eq!(reply.id, Some(1));
        w.players.get_mut(&2).unwrap().character.body.position = [37.5, 7., 27.5];
        w.vehicle_command(1, failed);
        assert_eq!(w.vehicle_result(1), Some(&reply));
        assert_eq!(w.frontier.energy, ledger);
        assert_eq!(vehicle(&w).revision, revision);
        assert_eq!(w.players[&1].character.inventory.revision, bag_revision);
        assert!(!w.take_survival_dirty());

        let retry = VehicleRequest {
            request_id: failed.request_id + 1,
            ..failed
        };
        w.vehicle_command(1, retry);
        let reply = w.vehicle_result(1).unwrap();
        assert!(reply.success && reply.valid());
        assert_eq!(reply.revision, Some(revision + 1));
        assert_eq!(
            w.players[&1].actions.garage.selection,
            Selection::Inspected(vehicle(&w).id)
        );
        assert_eq!(w.players[&1].actions.edit_after, w.tick + 6);
        assert!(w.take_survival_dirty());
        w.tick += 6;
        w.vehicle_command(1, retry);
        assert!(w.vehicle_result(1).unwrap().success);
        assert!(!w.take_survival_dirty());
        assert_eq!(vehicle(&w).revision, revision + 1);
        assert_eq!(
            w.players[&1].character.inventory.revision,
            bag_revision + bag_increment
        );
        assert_eq!(
            w.players[&1].character.inventory.slots[15],
            Some(stack("exa:plank", 1))
        );
        assert_eq!(vehicle(&w).assembly.fuel_millijoules(), tank);
        assert_eq!(w.frontier.energy.loaded_mj(), u128::from(fuel));
        assert_eq!(w.frontier.energy.discarded_mj(), u128::from(discarded));
        w.frontier
            .energy
            .check(&w.frontier.fleet.snapshot())
            .unwrap();
    }
}

#[test]
fn moving_fuel_as_cargo_and_servicing_parts_preserve_the_loaded_balance() {
    let (mut w, _a) = world();
    assemble(&mut w);
    operate(&mut w, 1, LoadFuel { source: 15 }, true);
    let ledger = w.frontier.energy;
    let tank = vehicle(&w).assembly.fuel_millijoules();
    let revision = vehicle(&w).revision;
    let bag_revision = w.players[&1].character.inventory.revision;
    for op in [
        Deposit {
            from: 15,
            cargo_slot: 1,
            quantity: 1,
        },
        Remove {
            mount: VehicleSlot::Seat,
        },
        Withdraw {
            cargo_slot: 1,
            target: Some(15),
            quantity: 1,
        },
    ] {
        operate(&mut w, 1, op, true);
        assert_eq!(w.frontier.energy, ledger);
        assert_eq!(vehicle(&w).assembly.fuel_millijoules(), tank);
        let carried = w.players[&1].character.inventory.slots[15].as_ref();
        let stored = vehicle(&w).cargo[1].as_ref();
        assert!(carried.is_some() ^ stored.is_some());
        assert_eq!(carried.or(stored), Some(&stack("exa:plank", 1)));
    }
    assert_eq!(vehicle(&w).revision, revision + 3);
    assert_eq!(w.players[&1].character.inventory.revision, bag_revision + 3);
    assert!(vehicle(&w).cargo[1].is_none());
}
