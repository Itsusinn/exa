use super::*;
use crate::assembly::tests::device;

const MAX: u64 = i64::MAX as u64;

#[track_caller]
fn reject(w: &mut VoxelWorld, command: EquipmentCommand, expected: &str) {
    let devices = w.terrain.equipment.clone();
    let ledger = w.industry.ledger();
    let revision = w.industry.revision();
    let next_id = w.industry.next_equipment_id();
    let p = &w.players[&1];
    let bag = p.character.inventory.clone();
    let cooldown = p.actions.edit_after;
    let sounds = p.pending_sounds();

    let error = w.apply_equipment_command(1, command).unwrap_err();
    assert_eq!(error.to_string(), expected);
    assert_eq!(w.terrain.equipment, devices);
    assert_eq!(w.industry.ledger(), ledger);
    assert_eq!(w.industry.revision(), revision);
    assert_eq!(w.industry.next_equipment_id(), next_id);
    let p = &w.players[&1];
    assert_eq!(p.character.inventory, bag);
    assert_eq!(p.actions.edit_after, cooldown);
    assert_eq!(p.pending_sounds(), sounds);
}

#[test]
fn last_id_places_once_and_removal_can_spend_the_last_revisions() {
    let (mut w, _rx) = world();
    *w.industry.next_equipment_id_for_test_mut() = MAX - 1;
    *w.industry.revision_for_test_mut() = MAX - 2;
    w.players.get_mut(&1).unwrap().character.inventory.revision = MAX - 2;
    let before = w.players[&1].character.inventory.clone();
    place_tank(&mut w);
    let placed = &w.terrain.equipment[&(MAX - 1)];
    assert_eq!((placed.id, placed.revision), (MAX - 1, MAX - 1));
    assert_eq!(w.industry.next_equipment_id(), MAX);
    assert_eq!(w.industry.revision(), MAX - 1);
    assert_eq!(w.players[&1].character.inventory.revision, MAX - 1);
    w.tick = 6;
    w.apply_equipment_command(1, remove(&w, MAX - 1)).unwrap();
    assert!(w.terrain.equipment.is_empty());
    assert_eq!(w.industry.next_equipment_id(), MAX);
    assert_eq!(w.industry.revision(), MAX);
    let p = &w.players[&1];
    assert_eq!(p.character.inventory.slots, before.slots);
    assert_eq!(p.character.inventory.revision, MAX);
    assert_eq!(p.actions.edit_after, 12);
    assert_eq!(p.pending_sounds(), 2);
    w.tick = 12;
    let command = tank_command(&w);
    reject(&mut w, command, "inventory revision exhausted");
}

#[test]
fn world_capacity_rejection_precedes_slot_validation() {
    let (mut w, _rx) = world();
    for id in 1..=MAX_EQUIPMENT as u64 {
        let origin = [(id % 32) as i32, 90, (id / 32) as i32 - 1];
        w.terrain
            .equipment
            .insert(id, device(id, EquipmentKind::Pipe, origin));
    }
    *w.industry.next_equipment_id_for_test_mut() = MAX_EQUIPMENT as u64 + 1;
    let mut command = tank_command(&w);
    if let EquipmentCommand::Place { slot, .. } = &mut command {
        *slot = u8::MAX;
    }
    reject(
        &mut w,
        command,
        &format!("世界设备数量已达到 {MAX_EQUIPMENT} 台上限。"),
    );
}

#[test]
fn mismatched_ledger_rejects_both_edits_and_retries_charge_and_refund_once() {
    let (mut w, _rx) = world();
    let mut generator = device(1, EquipmentKind::Generator, [8, 81, 8]);
    generator.utility = Some(UtilityInventory::Fuel(17));
    w.terrain.equipment.insert(1, generator.clone());
    *w.industry.next_equipment_id_for_test_mut() = 2;
    let initial = w.players[&1].character.inventory.clone();
    let place = tank_command(&w);
    let mismatch = "industrial ledger does not match equipment";
    reject(&mut w, place.clone(), mismatch);
    w.industry.ledger_for_test_mut().utility.fuel_loaded_mj = 17;
    w.apply_equipment_command(1, place).unwrap();
    assert_eq!(w.terrain.equipment[&2].revision, 1);
    assert_eq!(
        w.players[&1].character.inventory.revision,
        initial.revision + 1
    );
    assert_eq!(w.industry.next_equipment_id(), 3);

    w.tick = 6;
    let take = remove(&w, 2);
    w.industry.ledger_for_test_mut().utility.fuel_loaded_mj = 18;
    reject(&mut w, take.clone(), mismatch);
    w.industry.ledger_for_test_mut().utility.fuel_loaded_mj = 17;
    w.apply_equipment_command(1, take).unwrap();
    assert_eq!(w.terrain.equipment.len(), 1);
    assert_eq!(w.terrain.equipment[&1], generator);
    assert_eq!(w.industry.next_equipment_id(), 3);
    assert_eq!(w.industry.revision(), 2);
    let p = &w.players[&1];
    assert_eq!(p.character.inventory.slots, initial.slots);
    assert_eq!(p.character.inventory.revision, initial.revision + 2);
    assert_eq!(p.pending_sounds(), 2);
}

#[test]
fn removal_checks_capacity_before_bag_revision_and_refunds_into_a_hole() {
    let (mut w, _rx) = world();
    place_tank(&mut w);
    w.tick = 6;
    let bag = &mut w.players.get_mut(&1).unwrap().character.inventory;
    bag.slots.fill(Some(InventoryEntry {
        item_id: "exa:stone".into(),
        instance: None,
        quantity: 64,
    }));
    bag.revision = MAX;
    let take = remove(&w, 1);
    reject(&mut w, take.clone(), "物品栏已满，无法收取设备。");
    w.players.get_mut(&1).unwrap().character.inventory.slots[7] = None;
    reject(&mut w, take, "inventory revision exhausted");
    w.players.get_mut(&1).unwrap().character.inventory.revision = MAX - 1;
    w.apply_equipment_command(1, remove(&w, 1)).unwrap();
    let bag = &w.players[&1].character.inventory;
    assert_eq!(bag.revision, MAX);
    let refund = bag.slots[7].as_ref().unwrap();
    assert_eq!(refund.item_id, TANK_ITEM);
    assert_eq!(refund.quantity, 1);
}

#[test]
fn rack_cannot_be_recovered_while_supporting_a_pipe() {
    let (mut w, _rx) = world();
    let origin = [-1, 81, 15];
    w.terrain
        .equipment
        .insert(1, device(1, EquipmentKind::PipeRack, origin));
    w.terrain
        .equipment
        .insert(2, device(2, EquipmentKind::Pipe, origin));
    *w.industry.next_equipment_id_for_test_mut() = 3;
    let (yaw, pitch) = aim(&w, [-0.9, 81.1, 15.5]);
    let command = EquipmentCommand::Remove {
        id: 1,
        revision: 0,
        yaw,
        pitch,
        inventory_revision: w.players[&1].character.inventory.revision,
    };
    reject(&mut w, command, "请先拆除管架承托的管道。");
}

#[test]
fn control_and_construction_reject_clock_overflow_before_publication() {
    let (mut w, _rx) = world();
    w.tick = u64::MAX - 5;
    let place = tank_command(&w);
    reject(&mut w, place, "操作时间已耗尽。");
    w.terrain
        .equipment
        .insert(1, device(1, EquipmentKind::Pump, [-1, 81, 15]));
    *w.industry.next_equipment_id_for_test_mut() = 2;
    let (yaw, pitch) = aim(&w, [-0.5, 81.5, 15.5]);
    let configure = |opening| EquipmentCommand::Configure {
        id: 1,
        revision: 0,
        yaw,
        pitch,
        enabled: true,
        opening,
        pump_reversed: true,
    };
    reject(&mut w, configure(0.5), "操作时间已耗尽。");
    w.tick = u64::MAX - 6;
    *w.industry.revision_for_test_mut() = MAX;
    reject(&mut w, configure(f64::NAN), "无效设备设置。");
    reject(&mut w, configure(0.5), "inventory revision exhausted");
    *w.industry.revision_for_test_mut() = MAX - 1;
    let before = w.players[&1].character.inventory.clone();
    w.apply_equipment_command(1, configure(0.5)).unwrap();
    let pump = &w.terrain.equipment[&1];
    assert!(pump.enabled && pump.pump_reversed);
    assert_eq!(pump.opening, 0.5);
    assert_eq!(pump.revision, MAX);
    assert_eq!(w.industry.revision(), MAX);
    assert_eq!(w.industry.next_equipment_id(), 2);
    let p = &w.players[&1];
    assert_eq!(p.actions.edit_after, u64::MAX);
    assert_eq!(p.character.inventory, before);
    assert_eq!(p.pending_sounds(), 0);
}

#[test]
fn unit_failure_replays_until_a_new_request_and_keeps_the_charge_and_reading() {
    let (mut w, _rx) = world();
    let mut kettle = device(1, EquipmentKind::Reboiler, [0, 81, 15]);
    crate::process::charge(&mut kettle, [1000.0, 500.0], 320.0).unwrap();
    w.terrain.equipment.insert(1, kettle);
    *w.industry.next_equipment_id_for_test_mut() = 2;
    assert!(w.apply_industry_result(0, Err("test pause".into())));
    let mut expected = w.terrain.equipment[&1].clone();
    assert!(expected.reading.is_some());
    w.players.get_mut(&1).unwrap().character.body.position = [1.5, 81.0, 19.0];
    let (yaw, pitch) = aim(&w, [1.5, 82.0, 17.5]);
    let request = |request_id| EquipmentCommand::SetUnitEnabled {
        request_id,
        id: 1,
        revision: 0,
        yaw,
        pitch,
        enabled: true,
    };
    let mismatch = "industrial ledger does not match equipment";
    w.industry.ledger_for_test_mut().utility.fuel_loaded_mj = 1;
    reject(&mut w, request(1), mismatch);
    w.industry.ledger_for_test_mut().utility.fuel_loaded_mj = 0;
    reject(&mut w, request(1), mismatch);

    let bag = w.players[&1].character.inventory.clone();
    let ledger = w.industry.ledger();
    expected.reading = None;
    expected.revision = w.industry.revision() + 1;
    expected.unit_enabled = true;
    w.apply_equipment_command(1, request(2)).unwrap();
    assert_eq!(w.terrain.equipment[&1], expected);
    assert_eq!(w.players[&1].character.inventory, bag);
    assert_eq!(w.industry.ledger(), ledger);
    assert_eq!(w.industry.revision(), expected.revision);
    assert_eq!(w.players[&1].actions.edit_after, 6);
}
