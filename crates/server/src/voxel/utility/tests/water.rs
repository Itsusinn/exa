use super::*;

fn fill(w: &mut VoxelWorld, liters: f64) -> UtilityAction {
    let tank = w.terrain.equipment.get_mut(&1).unwrap();
    let (moles, energy) = crate::process::fill_water(tank, liters, 293.15).unwrap();
    w.industry.ledger_for_test_mut().injected_moles += moles;
    w.industry.ledger_for_test_mut().injected_energy_j += energy;
    *w.industry.revision_for_test_mut() += 1;
    DrainWater {
        expected_moles: tank.contents[0].moles,
        expected_internal_energy_j: tank.internal_energy_j,
    }
}

#[test]
fn exact_residual_drain_accounts_for_gravity_and_never_grants_drinks() {
    let (mut w, _rx) = world(Tank);
    let empty = DrainWater {
        expected_moles: 0.,
        expected_internal_energy_j: 0.,
    };
    act(&mut w, empty, false);
    let confirmation = fill(&mut w, 0.123);
    let mut neighbor = device(2, Tank, [32, 20, 30]);
    let (moles, energy) = crate::process::fill_water(&mut neighbor, 7., 288.15).unwrap();
    w.industry.ledger_for_test_mut().injected_moles += moles;
    w.industry.ledger_for_test_mut().injected_energy_j += energy;
    w.terrain.equipment.insert(2, neighbor.clone());
    *w.industry.next_equipment_id_for_test_mut() = 3;
    remove(&mut w);
    assert!(
        w.players[&1].actions.container_error.contains("物料"),
        "Missing material warning on drain"
    );
    let before = w.players[&1].character.inventory.clone();
    let tank = &w.terrain.equipment[&1];
    let moles = tank.contents[0].moles;
    let joules = crate::process::stored_energy_j(tank);
    assert!(joules > tank.internal_energy_j);
    act(&mut w, confirmation, true);
    assert_eq!(w.industry.ledger().drained_moles, moles);
    assert_eq!(w.industry.ledger().drained_energy_j, joules);
    assert_eq!(w.industry.ledger().utility, UtilityLedger::default());
    assert_eq!(w.players[&1].character.inventory, before);
    assert_eq!(w.terrain.equipment[&2], neighbor);
    assert!(w.terrain.equipment[&1].is_empty());
    assert_eq!(w.terrain.equipment[&1].internal_energy_j, 0.);
    w.tick += 6;
    act(&mut w, confirmation, false);
    remove(&mut w);
    assert!(!w.terrain.equipment.contains_key(&1));
}

#[test]
fn changing_water_or_energy_invalidates_confirmation_without_control_change() {
    let (mut w, _rx) = world(Tank);
    let old = fill(&mut w, 3.);
    let current = fill(&mut w, 1.);
    act(&mut w, old, false);
    let tank = &w.terrain.equipment[&1];
    let moles = tank.contents[0].moles;
    let energy = tank.internal_energy_j;
    for (expected_moles, expected_internal_energy_j) in [
        (moles.next_up(), energy),
        (moles, energy.next_down()),
        (f64::NAN, energy),
        (moles, f64::INFINITY),
    ] {
        act(
            &mut w,
            DrainWater {
                expected_moles,
                expected_internal_energy_j,
            },
            false,
        );
    }
    w.industry.ledger_for_test_mut().drained_energy_j = 1e24;
    act(&mut w, current, false);
    w.industry.ledger_for_test_mut().drained_energy_j = 0.;
    act(&mut w, current, true);
}

#[test]
fn wrong_kind_unknown_mixed_and_invalid_water_are_preserved() {
    let (mut w, _rx) = world(Tank);
    let action = fill(&mut w, 2.);
    let original = w.terrain.equipment[&1].clone();
    for case in 0..4 {
        let mut d = original.clone();
        match case {
            0 => d.kind = EquipmentKind::Vessel,
            1 => d.contents[0].material = "unknown:water".into(),
            2 => d.contents.push(MaterialAmount {
                material: "other:liquid".into(),
                moles: 3.,
            }),
            _ => d.internal_energy_j = 1e16,
        }
        let confirmation = if case == 3 {
            DrainWater {
                expected_moles: d.contents[0].moles,
                expected_internal_energy_j: d.internal_energy_j,
            }
        } else {
            action
        };
        w.terrain.equipment.insert(1, d);
        act(&mut w, confirmation, false);
    }
}
