use super::*;
use InventoryCommand::Select;

fn world() -> VoxelWorld {
    let mut w = VoxelWorld::fixture(1);
    let (tx, _rx) = mpsc::channel(64);
    w.register_player(1, tx).unwrap();
    w
}

fn bag_mut(w: &mut VoxelWorld) -> &mut PlayerInventory {
    &mut w.players.get_mut(&1).unwrap().character.inventory
}

fn stack(item_id: &str, quantity: u32) -> InventoryEntry {
    InventoryEntry {
        item_id: item_id.into(),
        quantity,
        instance: None,
    }
}

fn crowbar(uuid: u8, durability: u32) -> InventoryEntry {
    InventoryEntry {
        item_id: CROWBAR.into(),
        quantity: 1,
        instance: Some(ItemInstance {
            uuid: [uuid; 16],
            durability,
        }),
    }
}

fn quick(revision: u64, slot: u8) -> InventoryCommand {
    InventoryCommand::QuickMove { revision, slot }
}

fn move_items(revision: u64, from: u8, to: u8, quantity: u32) -> InventoryCommand {
    InventoryCommand::Move {
        revision,
        from,
        to,
        quantity,
    }
}

#[track_caller]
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
    let mut w = VoxelWorld::fixture(1);
    w.mode = GameMode::Survival;
    let (tx, _rx) = mpsc::channel(64);
    w.register_profile(1, [1; 16], "Alice".into(), tx).unwrap();
    let bag = bag_mut(&mut w);
    *bag = PlayerInventory::default();
    bag.slots[0] = Some(stack("exa:wood", 1));
    bag.slots[HOTBAR_SLOTS..].fill(Some(stack("exa:supplies", 64)));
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

    reject(&mut w, quick(1, 9), "物品栏已变化，请重试。");
    reject(&mut w, move_items(0, 9, 10, 1), "目标堆叠已满。");
    reject(&mut w, quick(0, 0), "目标物品栏已满。");
    reject(&mut w, quick(0, u8::MAX), "无效槽位。");
    reject(
        &mut w,
        move_items(0, 9, 0, 1),
        "拆分的物品不能交换不同物品。",
    );

    w.inventory_command(1, quick(0, 9));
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
    let bag = bag_mut(&mut w);
    bag.slots[0] = Some(crowbar(6, 5));
    let mut expected = bag.clone();
    expected.slots.swap(0, HOTBAR_SLOTS);
    expected.revision = 1;
    w.inventory_command(1, quick(0, 0));
    assert_eq!(w.players[&1].character.inventory, expected);
}

#[test]
fn revision_exhaustion_precedes_slot_validation_but_allows_selection() {
    let mut w = world();
    let max = i64::MAX as u64;
    let bag = bag_mut(&mut w);
    bag.revision = max - 1;
    bag.slots[0] = Some(stack("exa:supplies", 1));
    let mut expected = bag.clone();
    expected.slots.swap(0, 9);
    expected.revision = max;
    w.inventory_command(1, move_items(max - 1, 0, 9, 1));
    assert_eq!(w.players[&1].character.inventory, expected);

    reject(&mut w, quick(max - 1, 9), "物品栏已变化，请重试。");
    reject(&mut w, quick(max, 9), "inventory revision exhausted");
    reject(
        &mut w,
        move_items(max, 0, 0, 0),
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
    bag_mut(&mut w).slots[0] = Some(stack("exa:supplies", 16));
    let command = move_items(0, 0, 9, 8);
    w.apply_inventory_command(1, command.clone()).unwrap();
    let before = w.players[&1].character.inventory.clone();
    assert!(w.apply_inventory_command(1, command).is_err());
    assert_eq!(w.players[&1].character.inventory, before);
    w.apply_inventory_command(1, Select { slot: 8 }).unwrap();
    assert_eq!(w.players[&1].character.inventory.selected, 8);
    assert!(w.apply_inventory_command(1, Select { slot: 9 }).is_err());
    w.apply_inventory_command(1, quick(1, 9)).unwrap();
    let bag = &w.players[&1].character.inventory;
    assert!(bag.slots[9].is_none());
    assert_eq!(bag.slots[0], Some(stack("exa:supplies", 16)));
    assert_eq!(bag.selected, 8);
}

#[test]
fn ground_pickup_removes_only_the_accepted_instance_in_place() {
    let mut w = world();
    let first = w.ground.items()[0].clone();
    let tool = crowbar(17, 3);
    let dropped = GroundItem3d {
        id: 75,
        item_id: tool.item_id.clone(),
        instance: tool.instance,
        position: first.position,
    };
    let last = GroundItem3d {
        id: 76,
        ..first.clone()
    };
    let items = [first, dropped, last];
    w.ground.replace_items(items.to_vec());
    bag_mut(&mut w).revision = i64::MAX as u64;
    w.pickup_item(1, 1);
    assert_eq!(w.ground.items(), items);
    assert!(w.players[&1].character.inventory.is_empty());
    bag_mut(&mut w).revision -= 1;
    w.pickup_item(1, 1);
    let [first, _, last] = items;
    assert_eq!(w.ground.items(), [first, last]);
    let bag = &w.players[&1].character.inventory;
    assert_eq!(bag.revision, i64::MAX as u64);
    assert_eq!(bag.slots[0], Some(tool));
}

#[test]
fn full_inventory_does_not_delete_ground_item() {
    let mut w = world();
    bag_mut(&mut w).slots.fill(Some(stack("exa:supplies", 64)));
    let items = w.ground.snapshot();
    w.pickup_item(1, 0);
    assert_eq!(w.ground.items(), items);
    assert_eq!(w.players[&1].character.inventory.revision, 0);
    bag_mut(&mut w).slots[35] = None;
    w.pickup_item(1, 0);
    assert!(w.ground.items().is_empty());
    let bag = &w.players[&1].character.inventory;
    assert_eq!(bag.slots[35].as_ref().unwrap().quantity, 1);
    assert_eq!(bag.revision, 1);
}
