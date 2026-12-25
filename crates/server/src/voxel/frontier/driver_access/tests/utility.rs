use super::*;
use exa_model::utility::{fuel_millijoules, PURIFIER_MILLIJOULES_PER_SERVING};
use UtilityAction::*;

const LOAD: UtilityAction = LoadFuel {
    slot: 0,
    expected_inventory_revision: 0,
};

fn request(w: &VoxelWorld, request_id: u64, action: UtilityAction) -> UtilityRequest {
    let point = if matches!(action, DrainWater { .. }) {
        [-0.5, 16.6, -3.5]
    } else {
        [-0.5, 16.5, -2.5]
    };
    let (yaw, pitch) = sight(w, 1, point);
    UtilityRequest {
        player_id: 1,
        generation: w.players[&1].character.life.generation,
        request_id,
        id: 1,
        revision: w.terrain.equipment[&1].revision,
        yaw,
        pitch,
        action,
    }
}

fn reply(w: &VoxelWorld, id: u32) -> Option<UtilityResult> {
    w.survival_view(&w.players[&id]).unwrap().utility
}

#[test]
fn visible_generator_rejects_paid_load_once_without_spending_or_leaking_the_ticket() {
    let (mut w, car, mut rx) = world(CAR, 0.);
    let mut peer = login(&mut w, 2, [2., 15., -2.5]);
    while rx.try_recv().is_ok() {}
    seed(&mut w, EquipmentKind::Generator, [-1, 16, -3]);
    hold(&mut w, "exa:wood", 2);
    w.players.get_mut(&1).unwrap().actions.container_error = "保留背包反馈".into();
    let load = request(&w, 3, LOAD);
    for invalid in [
        UtilityRequest {
            player_id: 2,
            ..load
        },
        UtilityRequest {
            generation: load.generation + 1,
            ..load
        },
        UtilityRequest {
            request_id: 0,
            ..load
        },
        UtilityRequest {
            request_id: u64::MAX,
            ..load
        },
    ] {
        unchanged(&mut w, |w| {
            w.equipment_command(1, EquipmentCommand::Utility(invalid))
        });
        assert!(reply(&w, 1).is_none());
    }
    let bag = w.players[&1].character.inventory.clone();
    w.take_survival_dirty();
    unchanged(&mut w, |w| {
        w.equipment_command(1, EquipmentCommand::Utility(load));
        assert_eq!(
            w.players[&1].character.inventory, bag,
            "driver spent wood loading a visible generator"
        );
    });
    assert!(
        w.players[&1].actions.container_error == "保留背包反馈",
        "Inventory feedback was overwritten"
    );
    assert_eq!(
        w.terrain.equipment[&1].utility,
        Some(UtilityInventory::Fuel(0))
    );
    assert_eq!(w.industry.ledger().utility.fuel_loaded_mj, 0);
    assert_eq!(w.players[&1].actions.edit_after, 0);
    assert_eq!(w.industry.revision(), 0);
    let denial = reply(&w, 1).unwrap();
    assert_eq!((denial.request_id, denial.id), (3, 1));
    assert!(!denial.success);
    assert!(denial.message == DENIED, "Wrong seated action rejection");
    assert!(reply(&w, 2).is_none());
    assert!(peer.try_recv().is_err() && rx.try_recv().is_err());
    leave(&mut w, car, WALK);
    for retry in [
        load,
        request(&w, 3, SetEnabled { enabled: true }),
        request(&w, 2, LOAD),
    ] {
        unchanged(&mut w, |w| {
            w.equipment_command(1, EquipmentCommand::Utility(retry))
        });
        assert_eq!(reply(&w, 1).as_ref(), Some(&denial));
    }
    let fresh = request(&w, 4, LOAD);
    commit(&mut w, EquipmentCommand::Utility(fresh));
    assert!(reply(&w, 1).unwrap().success);
    assert!(
        w.players[&1].actions.container_error == "保留背包反馈",
        "Replay changed inventory feedback"
    );
    assert_eq!(
        w.players[&1].character.inventory.slots[0]
            .as_ref()
            .unwrap()
            .quantity,
        1
    );
    let fuel = fuel_millijoules("exa:wood").unwrap();
    assert_eq!(
        w.terrain.equipment[&1].utility,
        Some(UtilityInventory::Fuel(fuel))
    );
    assert_eq!(w.industry.ledger().utility.fuel_loaded_mj, fuel);
    w.tick += 6;
    w.take_survival_dirty();
    board(&mut w, car);
    for (ticket, action) in [
        (5, SetEnabled { enabled: true }),
        (
            6,
            DiscardFuel {
                expected_millijoules: fuel,
            },
        ),
    ] {
        let cmd = request(&w, ticket, action);
        unchanged(&mut w, |w| {
            w.equipment_command(1, EquipmentCommand::Utility(cmd))
        });
        let result = reply(&w, 1).unwrap();
        assert_eq!(result.request_id, ticket);
        assert!(!result.success);
        assert!(result.message == DENIED, "Wrong seated action rejection");
    }
    leave(&mut w, car, WALK);
    let discard = request(
        &w,
        7,
        DiscardFuel {
            expected_millijoules: fuel,
        },
    );
    commit(&mut w, EquipmentCommand::Utility(discard));
    assert_eq!(w.industry.ledger().utility.fuel_discarded_mj, fuel);
}

#[test]
fn neither_drinking_water_nor_raw_water_moves_until_a_fresh_request_on_foot() {
    for collect in [true, false] {
        let (mut w, car, _rx) = world(CAR, 0.);
        let action = if collect {
            seed(&mut w, EquipmentKind::WaterPurifier, [-1, 16, -3]);
            let ledger = &mut w.industry.ledger_for_test_mut().utility;
            ledger.produced = 2;
            ledger.purifier_mj = 2 * PURIFIER_MILLIJOULES_PER_SERVING;
            ledger.fuel_loaded_mj = ledger.purifier_mj;
            w.terrain.equipment.get_mut(&1).unwrap().utility =
                Some(UtilityInventory::DrinkingWater(2));
            CollectWater {
                servings: 2,
                expected_inventory_revision: 0,
            }
        } else {
            seed(&mut w, EquipmentKind::Tank, [-1, 15, -5]);
            let tank = w.terrain.equipment.get_mut(&1).unwrap();
            let (moles, energy) = crate::process::fill_water(tank, 1., 293.15).unwrap();
            w.industry.ledger_for_test_mut().injected_moles += moles;
            w.industry.ledger_for_test_mut().injected_energy_j += energy;
            DrainWater {
                expected_moles: tank.contents[0].moles,
                expected_internal_energy_j: tank.internal_energy_j,
            }
        };
        *w.industry.revision_for_test_mut() += 1;
        assert!(w.industry.ledger().valid_for(w.terrain.equipment.values()));
        let command = request(&w, 1, action);
        unchanged(&mut w, |w| {
            w.equipment_command(1, EquipmentCommand::Utility(command))
        });
        let result = reply(&w, 1).unwrap();
        assert!(!result.success);
        assert!(result.message == DENIED, "Wrong seated action rejection");
        leave(&mut w, car, WALK);
        unchanged(&mut w, |w| {
            w.equipment_command(1, EquipmentCommand::Utility(command))
        });
        let fresh = request(&w, 2, action);
        commit(&mut w, EquipmentCommand::Utility(fresh));
        assert!(reply(&w, 1).unwrap().success);
        if collect {
            assert_eq!(w.industry.ledger().utility.collected, 2);
            assert_eq!(
                w.players[&1].character.inventory.slots[0]
                    .as_ref()
                    .unwrap()
                    .quantity,
                2
            );
        } else {
            assert!(w.terrain.equipment[&1].contents.is_empty());
            assert!(w.industry.ledger().drained_moles > 0.);
        }
    }
}
