use super::*;

fn world() -> VoxelWorld {
    let mut w = VoxelWorld::fixture(1);
    let (tx, _rx) = mpsc::channel(64);
    w.register_player(1, tx).unwrap();
    w
}

fn reject(w: &mut VoxelWorld, command: InventoryCommand, expected: &str) {
    let before = w.players[&1].character.inventory.clone();
    let craft = w.craft_view(1);
    w.inventory_command(1, command);
    assert_eq!(w.players[&1].actions.container_error, expected);
    assert_eq!(w.players[&1].character.inventory, before);
    assert_eq!(w.craft_view(1), craft);
}

#[test]
fn selection_and_rejections_keep_crafting_until_a_move_succeeds() {
    use InventoryCommand::{Move, QuickMove, Select};

    let mut w = VoxelWorld::fixture(1);
    w.mode = GameMode::Survival;
    let (tx, _rx) = mpsc::channel(64);
    w.register_profile(1, [1; 16], "Alice".into(), tx).unwrap();
    let bag = &mut w.players.get_mut(&1).unwrap().character.inventory;
    *bag = PlayerInventory::default();
    bag.slots[0] = Some(InventoryEntry {
        item_id: "exa:wood".into(),
        quantity: 1,
        instance: None,
    });
    bag.slots[HOTBAR_SLOTS..].fill(Some(InventoryEntry {
        item_id: "exa:supplies".into(),
        quantity: 64,
        instance: None,
    }));
    w.craft_request(
        1,
        CraftRequest {
            player_id: 1,
            generation: w.players[&1].character.life.generation,
            request_id: 1,
            revision: 0,
            action: CraftAction::Start {
                recipe_id: "exa:plank_from_oak_log".into(),
                target_slot: None,
            },
        },
    );
    let craft = w.craft_view(1).unwrap();
    assert!(craft.active.is_some());
    reject(&mut w, Select { slot: 9 }, "无效快捷栏槽位。");
    let mut expected = w.players[&1].character.inventory.clone();
    expected.selected = 8;
    w.inventory_command(1, Select { slot: 8 });
    assert!(w.players[&1].actions.container_error.is_empty());
    assert_eq!(w.players[&1].character.inventory, expected);
    assert_eq!(w.craft_view(1).unwrap(), craft);

    reject(
        &mut w,
        QuickMove {
            revision: 1,
            slot: 9,
        },
        "物品栏已变化，请重试。",
    );
    reject(
        &mut w,
        Move {
            revision: 0,
            from: 9,
            to: 10,
            quantity: 1,
        },
        "目标堆叠已满。",
    );
    reject(
        &mut w,
        QuickMove {
            revision: 0,
            slot: 0,
        },
        "目标物品栏已满。",
    );
    reject(
        &mut w,
        QuickMove {
            revision: 0,
            slot: u8::MAX,
        },
        "无效槽位。",
    );
    reject(
        &mut w,
        Move {
            revision: 0,
            from: 9,
            to: 0,
            quantity: 1,
        },
        "拆分的物品不能交换不同物品。",
    );

    w.inventory_command(
        1,
        QuickMove {
            revision: 0,
            slot: 9,
        },
    );
    expected.slots.swap(1, 9);
    expected.revision = 1;
    assert_eq!(w.players[&1].character.inventory, expected);
    assert!(w.players[&1].actions.container_error.is_empty());
    let after = w.craft_view(1).unwrap();
    assert!(after.active.is_none());
    assert_eq!(
        after.result.unwrap(),
        CraftResult {
            request_id: 1,
            status: CraftStatus::Interrupted,
            message: "背包物品改变，制作中断。".into(),
        }
    );
}

#[test]
fn quick_move_uses_the_tool_limit_and_preserves_the_instance() {
    let mut w = world();
    let tool = InventoryEntry {
        item_id: CROWBAR.into(),
        quantity: 1,
        instance: Some(ItemInstance {
            uuid: [6; 16],
            durability: 5,
        }),
    };
    let bag = &mut w.players.get_mut(&1).unwrap().character.inventory;
    bag.slots[0] = Some(tool);
    let mut expected = bag.clone();
    expected.slots.swap(0, HOTBAR_SLOTS);
    expected.revision = 1;
    w.inventory_command(
        1,
        InventoryCommand::QuickMove {
            revision: 0,
            slot: 0,
        },
    );
    assert_eq!(w.players[&1].character.inventory, expected);
}

#[test]
fn revision_exhaustion_precedes_slot_validation_but_allows_selection() {
    use InventoryCommand::{Move, QuickMove, Select};

    let mut w = world();
    let max = i64::MAX as u64;
    let bag = &mut w.players.get_mut(&1).unwrap().character.inventory;
    bag.revision = max - 1;
    bag.slots[0] = Some(InventoryEntry {
        item_id: "exa:supplies".into(),
        quantity: 1,
        instance: None,
    });
    let mut expected = bag.clone();
    expected.slots.swap(0, 9);
    expected.revision = max;
    w.inventory_command(
        1,
        Move {
            revision: max - 1,
            from: 0,
            to: 9,
            quantity: 1,
        },
    );
    assert_eq!(w.players[&1].character.inventory, expected);

    reject(
        &mut w,
        QuickMove {
            revision: max - 1,
            slot: 9,
        },
        "物品栏已变化，请重试。",
    );
    reject(
        &mut w,
        QuickMove {
            revision: max,
            slot: 9,
        },
        "inventory revision exhausted",
    );
    reject(
        &mut w,
        Move {
            revision: max,
            from: 0,
            to: 0,
            quantity: 0,
        },
        "inventory revision exhausted",
    );
    w.inventory_command(1, Select { slot: 1 });
    expected.selected = 1;
    assert_eq!(w.players[&1].character.inventory, expected);
    assert!(w.players[&1].actions.container_error.is_empty());
    w.players.get_mut(&1).unwrap().character.hp = 0;
    reject(&mut w, Select { slot: u8::MAX }, "当前无法操作物品栏。");
}

#[test]
fn inventory_commands_validate_revisions_and_hotbar_bounds() {
    let mut w = world();
    w.players.get_mut(&1).unwrap().character.inventory.slots[0] = Some(InventoryEntry {
        instance: None,
        item_id: "exa:supplies".into(),
        quantity: 16,
    });
    let command = InventoryCommand::Move {
        revision: 0,
        from: 0,
        to: 9,
        quantity: 8,
    };
    w.apply_inventory_command(1, command.clone()).unwrap();
    let before = w.players[&1].character.inventory.clone();
    assert!(w.apply_inventory_command(1, command).is_err());
    assert_eq!(w.players[&1].character.inventory, before);
    w.apply_inventory_command(1, InventoryCommand::Select { slot: 8 })
        .unwrap();
    assert_eq!(w.players[&1].character.inventory.selected, 8);
    assert!(w
        .apply_inventory_command(1, InventoryCommand::Select { slot: 9 })
        .is_err());
    w.apply_inventory_command(
        1,
        InventoryCommand::QuickMove {
            revision: 1,
            slot: 9,
        },
    )
    .unwrap();
    assert!(w.players[&1].character.inventory.slots[9].is_none());
    assert_eq!(
        w.players[&1].character.inventory.slots[0]
            .as_ref()
            .unwrap()
            .quantity,
        16
    );
    assert_eq!(w.players[&1].character.inventory.selected, 8);
}

#[test]
fn ground_pickup_removes_only_the_accepted_instance_in_place() {
    let mut w = world();
    let mut tool = w.ground.items_for_test_mut()[0].clone();
    tool.item_id = CROWBAR.into();
    tool.instance = Some(ItemInstance {
        uuid: [17; 16],
        durability: 3,
    });
    tool.id = 75;
    let mut last = w.ground.items_for_test_mut()[0].clone();
    last.id = 76;
    let first = w.ground.items_for_test()[0].clone();
    w.ground.replace_items(vec![first, tool.clone(), last]);
    let items = w.ground.items_for_test_mut().clone();
    w.players.get_mut(&1).unwrap().character.inventory.revision = i64::MAX as u64;
    w.pickup_item(1, 1);
    assert_eq!(w.ground.items_for_test().clone(), items);
    assert!(w.players[&1].character.inventory.is_empty());
    w.players.get_mut(&1).unwrap().character.inventory.revision -= 1;
    w.pickup_item(1, 1);
    assert_eq!(
        w.ground.items_for_test().clone(),
        [items[0].clone(), items[2].clone()]
    );
    let bag = &w.players[&1].character.inventory;
    assert_eq!(bag.revision, i64::MAX as u64);
    assert_eq!(
        bag.slots[0],
        Some(InventoryEntry {
            item_id: tool.item_id,
            quantity: 1,
            instance: tool.instance
        })
    );
}

#[test]
fn full_inventory_does_not_delete_ground_item() {
    let mut w = world();
    w.players
        .get_mut(&1)
        .unwrap()
        .character
        .inventory
        .slots
        .fill(Some(InventoryEntry {
            instance: None,
            item_id: "exa:supplies".into(),
            quantity: 64,
        }));
    let items = w.ground.items_for_test_mut().clone();
    w.pickup_item(1, 0);
    assert_eq!(w.ground.items_for_test().clone(), items);
    assert_eq!(w.players[&1].character.inventory.revision, 0);
    w.players.get_mut(&1).unwrap().character.inventory.slots[35] = None;
    w.pickup_item(1, 0);
    assert!(w.ground.items_for_test().is_empty());
    assert_eq!(
        w.players[&1].character.inventory.slots[35]
            .as_ref()
            .unwrap()
            .quantity,
        1
    );
    assert_eq!(w.players[&1].character.inventory.revision, 1);
}
