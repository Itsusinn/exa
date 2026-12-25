use super::*;

fn deposit(from: u8, cargo_slot: u8, quantity: u32) -> VehicleOperation {
    Deposit {
        from,
        cargo_slot,
        quantity,
    }
}

fn take(cargo_slot: u8, quantity: u32) -> VehicleOperation {
    Withdraw {
        cargo_slot,
        target: Some(20),
        quantity,
    }
}

#[test]
fn competing_readers_keep_original_revisions_and_failure_watermarks() {
    let (mut w, _a) = world();
    assemble(&mut w);
    let _b = login(&mut w, 2, B);
    assert!(w.vehicle_cargo(2).is_none());
    operate(&mut w, 2, take(4, 1), false);
    inspect(&mut w, 2, true);
    operate(&mut w, 1, deposit(2, 4, 3), false);
    operate(&mut w, 1, deposit(2, 4, 2), true);
    assert!(w.players[&1].character.inventory.slots[2].is_none());
    let stale = operation(&w, 2, take(4, 1));
    operate(&mut w, 1, take(4, 1), true);
    let refreshed = w.vehicle_cargo(2).unwrap();
    assert_eq!(refreshed.target, target(&w));
    assert_eq!(refreshed.slots.unwrap()[4], Some(stack(WATER_ID, 1)));
    run(&mut w, stale, false);
    let failure = w.vehicle_result(2).cloned();
    let retry_same_number = VehicleRequest {
        request_id: stale.request_id,
        ..operation(&w, 2, take(4, 1))
    };
    w.vehicle_command(2, retry_same_number);
    assert_eq!(w.vehicle_result(2).cloned(), failure);
    assert!(w.players[&2].character.inventory.slots[20].is_none());
    let mut bad_bag = operation(&w, 2, take(4, 1));
    if let VehicleAction::Operate {
        ref mut inventory_revision,
        ..
    } = bad_bag.action
    {
        *inventory_revision += 1;
    }
    run(&mut w, bad_bag, false);
    let req = operate(&mut w, 2, take(4, 1), true);
    let revision = w.players[&2].character.inventory.revision;
    w.vehicle_command(2, req);
    w.vehicle_command(2, stale);
    assert_eq!(w.players[&2].character.inventory.revision, revision);
    assert_eq!(w.vehicle_result(2).unwrap().request_id, req.request_id);
    for id in [1, 2] {
        assert_eq!(
            w.players[&id].character.inventory.slots[20],
            Some(stack(WATER_ID, 1))
        );
    }
    assert!(vehicle(&w).cargo[4].is_none());
}

#[test]
fn broken_box_withdrawal_preserves_worn_tool_and_permanent_reservation() {
    let (mut w, _a) = world();
    assemble(&mut w);
    let _b = login(&mut w, 2, B);
    let count = w.restored_instances.registered_count();
    let tool = w.players.get_mut(&1).unwrap().character.inventory.slots[0]
        .as_mut()
        .unwrap();
    tool.instance.as_mut().unwrap().durability = 3;
    let original = tool.clone();
    let uuid = original.instance.unwrap().uuid;
    assert!(w.restored_instances.contains(&uuid));
    operate(&mut w, 1, deposit(0, 8, 1), true);
    assert_eq!(vehicle(&w).cargo[8].as_ref(), Some(&original));
    assert_eq!(w.frontier.fleet.tool_owner(&uuid), Some(vehicle(&w).id));
    operate(
        &mut w,
        1,
        Remove {
            mount: VehicleSlot::CargoBox,
        },
        false,
    );
    damage(&mut w, VehicleSlot::CargoBox, 12000);
    inspect(&mut w, 2, true);
    operate(&mut w, 2, deposit(2, 1, 1), false);
    operate(&mut w, 2, take(8, 1), true);
    assert!(w.players[&1].character.inventory.slots[0].is_none());
    assert_eq!(
        w.players[&2].character.inventory.slots[20].as_ref(),
        Some(&original)
    );
    assert!(w.frontier.fleet.tool_owner(&uuid).is_none());
    assert!(w.restored_instances.contains(&uuid));
    assert_eq!(w.restored_instances.registered_count(), count);
}

#[test]
fn unregistered_loot_reserved_once_and_uuid_collisions_do_not_commit() {
    let (mut w, _a) = world();
    assemble(&mut w);
    let _b = login(&mut w, 2, B);
    let other = w.players[&2].character.inventory.slots[0]
        .as_ref()
        .unwrap()
        .instance
        .unwrap()
        .uuid;
    w.npcs
        .spawn((Npc::zombie(1 << 31, [34; 16], [29.5, 7., 31.5]),));
    let count = w.restored_instances.registered_count();
    for uuid in [B, other, [34; 16], [57; 16]] {
        w.players.get_mut(&1).unwrap().character.inventory.slots[19] = Some(InventoryEntry {
            item_id: "exa:craft/stone_knife".into(),
            quantity: 1,
            instance: Some(ItemInstance {
                uuid,
                durability: 17,
            }),
        });
        operate(&mut w, 1, deposit(19, 3, 1), uuid == [57; 16]);
    }
    assert_eq!(w.restored_instances.registered_count(), count + 1);
    operate(&mut w, 1, take(3, 1), true);
    operate(&mut w, 1, deposit(20, 3, 1), true);
    assert_eq!(w.restored_instances.registered_count(), count + 1);
    let duplicate = vehicle(&w).cargo[3].clone();
    w.players.get_mut(&1).unwrap().character.inventory.slots[20] = duplicate;
    operate(&mut w, 1, deposit(20, 2, 1), false);
}

#[test]
fn full_inventory_blocks_whole_withdrawal_and_removal() {
    let (mut w, _a) = world();
    assemble(&mut w);
    operate(&mut w, 1, deposit(2, 0, 2), true);
    for slot in &mut w.players.get_mut(&1).unwrap().character.inventory.slots {
        if slot.is_none() {
            *slot = Some(stack("exa:plank", 1));
        }
    }
    operate(
        &mut w,
        1,
        Withdraw {
            cargo_slot: 0,
            quantity: 2,
            target: None,
        },
        false,
    );
    operate(
        &mut w,
        1,
        Remove {
            mount: VehicleSlot::Seat,
        },
        false,
    );
    assert_eq!(vehicle(&w).cargo[0], Some(stack(WATER_ID, 2)));
}

#[test]
fn fleet_veto_keeps_generated_tool_unregistered_even_after_replay() {
    let (mut w, _a) = world();
    // Same default-seed structure and draw as the village loot regression.
    // Move the generated instance through the real container transaction.
    let position = [945, 36, -1461];
    w.ensure_column([59, -92]).unwrap();
    w.players.get_mut(&1).unwrap().character.body.position = [945.5, 36., -1458.5];
    let tool = w.containers[&position].items[0].clone();
    let uuid = tool.instance.unwrap().uuid;
    w.container_command(1, ContainerCommand::Open { position });
    w.container_command(
        1,
        ContainerCommand::Transfer {
            position,
            revision: w.containers[&position].revision,
            inventory_revision: w.players[&1].character.inventory.revision,
            slot: 0,
            target: Some(19),
            quantity: 1,
            deposit: false,
        },
    );
    assert_eq!(
        w.players[&1].character.inventory.slots[19].as_ref(),
        Some(&tool)
    );
    w.container_command(1, ContainerCommand::Close);
    w.players.get_mut(&1).unwrap().character.body.position = FEET;
    assemble(&mut w);
    assert!(!w.restored_instances.contains(&uuid));
    let deadline = w.players[&1].actions.edit_after;

    // A side overlap does not obstruct the ray. Only Fleet's final
    // destination check rejects this otherwise valid prepared transfer.
    let _b = login(&mut w, 2, B);
    w.players.get_mut(&2).unwrap().character.body.position = [38.25, 7., 30.5];
    w.take_survival_dirty();
    let count = w.restored_instances.registered_count();
    let before = (
        w.frontier.fleet.snapshot(),
        w.frontier.energy,
        w.players[&1].character.inventory.clone(),
        count,
    );
    let failed = operate(&mut w, 1, deposit(19, 3, 1), false);
    let reply = w.vehicle_result(1).unwrap().clone();
    assert_eq!(reply.id, Some(1));
    assert!(
        reply.message == "车身被阻挡或支承不足，更新失败。",
        "Wrong blocked vehicle update error"
    );
    assert_eq!(w.players[&1].actions.edit_after, deadline);
    assert!(!w.restored_instances.contains(&uuid));
    assert!(!w.survival_dirty);

    w.players.get_mut(&2).unwrap().character.body.position = [37.5, 7., 27.5];
    w.vehicle_command(1, failed);
    assert_eq!(w.vehicle_result(1), Some(&reply));
    assert_eq!(
        before,
        (
            w.frontier.fleet.snapshot(),
            w.frontier.energy,
            w.players[&1].character.inventory.clone(),
            w.restored_instances.registered_count()
        )
    );
    assert_eq!(w.players[&1].actions.edit_after, deadline);
    assert!(!w.survival_dirty);
    assert!(!w.restored_instances.contains(&uuid));
    assert!(w.frontier.fleet.tool_owner(&uuid).is_none());

    let next = VehicleRequest {
        request_id: failed.request_id + 1,
        ..failed
    };
    run(&mut w, next, true);
    assert_eq!(vehicle(&w).cargo[3].as_ref(), Some(&tool));
    assert!(w.players[&1].character.inventory.slots[19].is_none());
    assert_eq!(w.frontier.fleet.tool_owner(&uuid), Some(vehicle(&w).id));
    assert!(w.restored_instances.contains(&uuid));
    assert_eq!(w.restored_instances.registered_count(), count + 1);
}
