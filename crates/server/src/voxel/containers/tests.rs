use super::*;

const CHEST_POS: [i32; 3] = [26, 7, 30];

const OPEN: ContainerCommand = ContainerCommand::Open {
    position: CHEST_POS,
};

fn stack(item_id: &str, quantity: u32) -> InventoryEntry {
    InventoryEntry {
        item_id: item_id.into(),
        quantity,
        instance: None,
    }
}

#[track_caller]
fn assert_supplies(w: &VoxelWorld, id: u32, slot: usize, quantity: u32) {
    assert_eq!(
        w.players[&id].character.inventory.slots[slot],
        Some(stack("exa:supplies", quantity))
    );
}

fn world() -> VoxelWorld {
    let mut w = VoxelWorld::fixture(7);
    w.npcs.clear();
    for id in 1..=2 {
        let (tx, _rx) = mpsc::channel(64);
        w.register_player(id, tx).unwrap();
        w.players.get_mut(&id).unwrap().character.body.position = [25.5 + id as f32, 7.0, 32.0];
        w.apply_container_command(id, OPEN).unwrap();
    }
    w.players.get_mut(&1).unwrap().character.inventory.slots[0] = Some(stack("exa:supplies", 3));
    w
}

fn transfer(revision: u64, quantity: u32, deposit: bool) -> ContainerCommand {
    transfer_at(revision, 0, None, quantity, deposit)
}

fn transfer_at(
    revision: u64,
    inventory_revision: u64,
    target: Option<u8>,
    quantity: u32,
    deposit: bool,
) -> ContainerCommand {
    ContainerCommand::Transfer {
        position: CHEST_POS,
        revision,
        inventory_revision,
        slot: 0,
        target,
        quantity,
        deposit,
    }
}

#[track_caller]
fn reject(w: &mut VoxelWorld, cmd: ContainerCommand, expected: &str) {
    let before = w.players[&1].character.inventory.clone();
    let chest = w.containers[&CHEST_POS].clone();
    assert_eq!(
        w.apply_container_command(1, cmd).unwrap_err().to_string(),
        expected
    );
    assert_eq!(w.players[&1].character.inventory, before);
    assert_eq!(w.containers[&CHEST_POS], chest);
}

#[test]
fn close_out_of_reach_and_reopen_after_another_player_deposits() {
    let mut w = world();
    let near = w.players[&2].character.body.position;
    w.players.get_mut(&2).unwrap().character.body.position = [50., 7., 50.];
    w.container_command(2, transfer(0, 1, false));
    assert_eq!(w.players[&2].actions.container_error, "箱子太远或被遮挡。");
    for _ in 0..2 {
        w.container_command(2, ContainerCommand::Close);
        assert_eq!(w.players[&2].actions.open_container, None);
        assert!(w.players[&2].actions.container_error.is_empty());
        assert_eq!(w.players[&1].actions.open_container, Some(CHEST_POS));
    }

    w.container_command(1, transfer(0, 1, true));
    let chest = w.containers[&CHEST_POS].clone();
    assert_eq!(chest.revision, 1);
    let bag = w.players[&2].character.inventory.clone();
    w.container_command(2, OPEN);
    assert_eq!(w.players[&2].actions.container_error, "箱子太远或被遮挡。");
    assert_eq!(w.players[&2].actions.open_container, None);

    w.players.get_mut(&2).unwrap().character.body.position = near;
    w.container_command(2, transfer(0, 1, false));
    assert_eq!(w.players[&2].actions.container_error, "请先打开箱子。");
    w.container_command(2, OPEN);
    assert_eq!(w.players[&2].actions.open_container, Some(CHEST_POS));
    assert!(w.players[&2].actions.container_error.is_empty());
    w.container_command(2, transfer(0, 1, false));
    assert_eq!(
        w.players[&2].actions.container_error,
        "箱子内容已变化，请重试。"
    );
    assert_eq!(w.containers[&CHEST_POS], chest);
    assert_eq!(w.players[&2].character.inventory, bag);

    w.container_command(2, transfer(1, 1, false));
    assert!(w.players[&2].actions.container_error.is_empty());
    assert_eq!(w.players[&2].character.inventory.revision, 1);
    assert_eq!(
        w.players[&2].character.inventory.slots[0].as_ref(),
        chest.items.first()
    );
    assert_eq!(w.containers[&CHEST_POS].revision, 2);
    assert!(w.containers[&CHEST_POS].items.is_empty());
}

#[test]
fn worn_tools_transfer_individually_and_retain_identity_across_all_owners() {
    let dir = crate::test_dir("container-tests");
    let path = dir.path().join("world.bin");
    let mut w = world();
    let tool = |n: u8| InventoryEntry {
        item_id: CROWBAR.into(),
        quantity: 1,
        instance: Some(ItemInstance {
            uuid: [n; 16],
            durability: n.into(),
        }),
    };
    for id in 1..=2 {
        let p = w.players.get_mut(&id).unwrap();
        p.profile.uuid = Some([id as u8; 16]);
        p.profile.name = format!("player{id}");
        p.character.inventory.slots[0] = Some(tool(id as u8));
        w.apply_container_command(id, transfer((id - 1).into(), 1, true))
            .unwrap();
    }
    assert_eq!(w.containers[&CHEST_POS].items, [tool(1), tool(2)]);
    w.ground.items_for_test_mut()[0].item_id = CROWBAR.into();
    w.ground.items_for_test_mut()[0].instance = tool(3).instance;
    w.save(&path).unwrap();
    let mut w = VoxelWorld::load(&path).unwrap();
    assert_eq!(w.containers[&CHEST_POS].items, [tool(1), tool(2)]);
    let (tx, _rx) = mpsc::channel(64);
    w.register_profile(2, [2; 16], "Bob".into(), tx.clone())
        .unwrap();
    w.apply_container_command(2, OPEN).unwrap();
    w.apply_container_command(2, transfer(2, 1, false)).unwrap();
    assert!(w.apply_container_command(2, transfer(2, 1, false)).is_err());
    assert_eq!(w.containers[&CHEST_POS].items, [tool(2)]);
    w.pickup_item(2, 0);
    w.unregister_player(2);
    w.save(&path).unwrap();
    let mut w = VoxelWorld::load(&path).unwrap();
    w.register_profile(3, [2; 16], "Bob".into(), tx).unwrap();
    assert_eq!(
        &w.players[&3].character.inventory.slots[..2],
        &[Some(tool(1)), Some(tool(3))]
    );
    assert!(w.ground.items_for_test().is_empty());
    let before = std::fs::read(&path).unwrap();
    w.containers.get_mut(&CHEST_POS).unwrap().items[0] = tool(3);
    assert!(w.save(&path).is_err());
    assert_eq!(std::fs::read(&path).unwrap(), before);
}

#[test]
fn death_and_leaving_reach_close_the_authoritative_container() {
    let mut w = world();
    let (tx, mut rx) = mpsc::channel(64);
    w.players.get_mut(&1).unwrap().connection.tx = tx;
    w.players.get_mut(&1).unwrap().character.body.position = [50.0, 7.0, 50.0];
    w.tick();
    assert!(w.players[&1].actions.open_container.is_none());
    while rx.try_recv().is_ok() {}
    w.players.get_mut(&1).unwrap().character.body.position = [26.5, 7.0, 32.0];
    w.apply_container_command(1, OPEN).unwrap();
    w.players.get_mut(&1).unwrap().character.hp = 0;
    w.tick();
    assert!(w.players[&1].actions.open_container.is_none());
    assert_eq!(w.players[&1].character.hp, 100);
}

#[test]
fn old_large_chest_stacks_split_into_player_slots_and_full_bag_rolls_back() {
    let mut w = world();
    let large_stack = stack("exa:supplies", 130);
    w.containers.get_mut(&CHEST_POS).unwrap().items = vec![large_stack.clone()];
    w.players.get_mut(&1).unwrap().character.inventory = PlayerInventory::default();
    w.apply_container_command(1, transfer(0, 130, false))
        .unwrap();
    let bag = &mut w.players.get_mut(&1).unwrap().character.inventory;
    assert_eq!(
        bag.iter().map(|s| s.quantity).collect::<Vec<_>>(),
        vec![64, 64, 2]
    );
    w.containers.get_mut(&CHEST_POS).unwrap().items = vec![large_stack];
    bag.slots.fill(Some(stack("exa:supplies", 64)));
    bag.slots[35] = None;
    reject(
        &mut w,
        transfer_at(1, 1, None, 65, false),
        "物品栏空间不足或目标物品不同。",
    );
    assert_eq!(w.containers[&CHEST_POS].items[0].quantity, 130);
    w.apply_container_command(1, transfer_at(1, 1, Some(35), 64, false))
        .unwrap();
    assert_eq!(w.containers[&CHEST_POS].items[0].quantity, 66);
    assert_supplies(&w, 1, 35, 64);
}

#[test]
fn competing_transfers_conserve_items_and_reject_stale_revision() {
    let mut w = world();
    w.apply_container_command(1, transfer(0, 2, true)).unwrap();
    assert_supplies(&w, 1, 0, 1);
    assert_eq!(w.containers[&CHEST_POS].items[0].quantity, 2);
    w.apply_container_command(2, transfer(1, 2, false)).unwrap();
    reject(&mut w, transfer(1, 2, false), "箱子内容已变化，请重试。");
    assert!(w.containers[&CHEST_POS].items.is_empty());
    assert_supplies(&w, 2, 0, 2);
    assert_supplies(&w, 1, 0, 1);
    assert_eq!(w.containers[&CHEST_POS].revision, 2);
}

#[test]
fn invalid_and_full_transfers_leave_both_sides_unchanged() {
    let mut w = world();
    for (quantity, error) in [
        (0, "无效物品或数量。"),
        (4, "物品数量不足。"),
        (u32::MAX, "无效物品或数量。"),
    ] {
        reject(&mut w, transfer(0, quantity, true), error);
    }
    assert_supplies(&w, 1, 0, 3);
    assert_eq!(w.containers[&CHEST_POS].revision, 0);
    let full = "箱子已满（24 格，工具独占一格）。";
    let c = w.containers.get_mut(&CHEST_POS).unwrap();
    c.items = (0..CONTAINER_SLOTS)
        .map(|i| stack(&format!("Item {i}"), 1))
        .collect();
    reject(&mut w, transfer(0, 1, true), full);
    w.containers.get_mut(&CHEST_POS).unwrap().items[0] =
        stack("exa:supplies", CONTAINER_STACK_LIMIT);
    reject(&mut w, transfer(0, 1, true), full);
    assert_supplies(&w, 1, 0, 3);
    assert_eq!(
        w.containers[&CHEST_POS].items[0].quantity,
        CONTAINER_STACK_LIMIT
    );
}

#[test]
fn revision_and_target_failures_preserve_both_snapshots_and_error_priority() {
    let mut w = world();
    let max = i64::MAX as u64;
    w.containers.get_mut(&CHEST_POS).unwrap().items = vec![stack("exa:supplies", 998)];
    reject(
        &mut w,
        transfer_at(1, 1, None, 0, true),
        "箱子内容已变化，请重试。",
    );
    reject(
        &mut w,
        transfer_at(0, 1, None, 1, false),
        "物品栏已变化，请重试。",
    );
    reject(
        &mut w,
        transfer_at(0, 0, Some(36), 1, false),
        "无效目标槽位。",
    );
    reject(
        &mut w,
        transfer_at(0, 0, Some(0), 62, false),
        "物品栏空间不足或目标物品不同。",
    );
    w.players.get_mut(&1).unwrap().character.inventory.revision = max - 1;
    w.containers.get_mut(&CHEST_POS).unwrap().revision = max - 1;
    w.apply_container_command(1, transfer_at(max - 1, max - 1, None, 1, true))
        .unwrap();
    assert_eq!(w.containers[&CHEST_POS].items[0].quantity, 999);
    assert_eq!(w.players[&1].character.inventory.revision, max);
    assert_eq!(w.containers[&CHEST_POS].revision, max);
    reject(
        &mut w,
        transfer_at(max, max, None, 1, false),
        "container revision exhausted",
    );
    w.containers.get_mut(&CHEST_POS).unwrap().revision = 0;
    reject(
        &mut w,
        transfer_at(0, max, None, 1, false),
        "inventory revision exhausted",
    );
}

#[test]
fn withdrawals_use_the_source_definition_limit_only() {
    let mut bag = PlayerInventory::default();
    bag.slots[0] = Some(stack("other", 64));
    bag.slots[8] = Some(stack("small", 4));
    let mut chest = ContainerSnapshot {
        position: CHEST_POS,
        revision: 0,
        items: vec![stack("small", 12)],
    };
    ownership::transfer(
        &mut bag,
        &mut chest,
        ownership::Transfer {
            revision: 0,
            inventory_revision: 0,
            slot: 0,
            target: None,
            quantity: 12,
            deposit: false,
        },
        5,
    )
    .unwrap();
    assert_eq!(bag.slots[0], Some(stack("other", 64)));
    assert_eq!(bag.slots[8], Some(stack("small", 5)));
    assert_eq!(
        &bag.slots[1..4],
        &[
            Some(stack("small", 5)),
            Some(stack("small", 5)),
            Some(stack("small", 1))
        ]
    );
    assert!(chest.items.is_empty());
}

#[test]
fn transfers_require_open_container_reach_and_unobstructed_sight() {
    let mut w = world();
    w.apply_container_command(1, ContainerCommand::Close)
        .unwrap();
    reject(&mut w, transfer(0, 1, true), "请先打开箱子。");
    w.apply_container_command(1, OPEN).unwrap();
    w.terrain.set([26, 8, 31], STONE);
    reject(&mut w, transfer(0, 1, true), "箱子太远或被遮挡。");
    w.terrain.set([26, 8, 31], AIR);
    w.players.get_mut(&1).unwrap().character.body.position = [50.0, 7.0, 50.0];
    reject(&mut w, transfer(0, 1, true), "箱子太远或被遮挡。");
    assert_supplies(&w, 1, 0, 3);
}
