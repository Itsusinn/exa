//! Pure slot operations. Callers commit a validated copy atomically.
use exa_protocol::{
    InventoryEntry, PlayerInventory, HOTBAR_SLOTS, INVENTORY_SLOTS, ITEM_STACK_LIMIT,
};

pub fn insert(limit: u32, slots: &mut [Option<InventoryEntry>], item: &InventoryEntry) -> u32 {
    if item.instance.is_some() && (item.quantity != 1 || limit != 1) {
        return 0;
    }
    let limit = limit.min(ITEM_STACK_LIMIT);
    let mut left = item.quantity;
    for slot in slots.iter_mut().flatten().filter(|s| s.stacks_with(item)) {
        let moved = left.min(limit.saturating_sub(slot.quantity));
        slot.quantity += moved;
        left -= moved;
    }
    for slot in slots.iter_mut().filter(|s| s.is_none()) {
        let moved = left.min(limit);
        if moved == 0 {
            break;
        }
        *slot = Some(InventoryEntry {
            quantity: moved,
            ..item.clone()
        });
        left -= moved;
    }
    item.quantity - left
}

pub fn move_stack(
    limit: u32,
    inventory: &mut PlayerInventory,
    from: usize,
    to: usize,
    quantity: u32,
) -> Result<(), &'static str> {
    if from >= INVENTORY_SLOTS || to >= INVENTORY_SLOTS || from == to || quantity == 0 {
        return Err("无效槽位或数量。");
    }
    let source = inventory.slots[from].clone().ok_or("源槽位为空。")?;
    if quantity > source.quantity || source.quantity > limit.min(ITEM_STACK_LIMIT) {
        return Err("物品数量不足。");
    }
    match &mut inventory.slots[to] {
        Some(target) if target.stacks_with(&source) => {
            let moved = quantity.min(limit.saturating_sub(target.quantity));
            if moved == 0 {
                return Err("目标堆叠已满。");
            }
            target.quantity += moved;
            inventory.slots[from].as_mut().unwrap().quantity -= moved;
        }
        Some(_) => {
            if quantity != source.quantity {
                return Err("拆分的物品不能交换不同物品。");
            }
            inventory.slots.swap(from, to);
            return Ok(());
        }
        None => {
            inventory.slots[to] = Some(InventoryEntry { quantity, ..source });
            inventory.slots[from].as_mut().unwrap().quantity -= quantity;
        }
    }
    if inventory.slots[from]
        .as_ref()
        .is_some_and(|s| s.quantity == 0)
    {
        inventory.slots[from] = None;
    }
    Ok(())
}

pub fn quick_move(
    limit: u32,
    inventory: &mut PlayerInventory,
    from: usize,
) -> Result<(), &'static str> {
    if from >= INVENTORY_SLOTS {
        return Err("无效槽位。");
    }
    let source = inventory.slots[from].clone().ok_or("源槽位为空。")?;
    let range = if from < HOTBAR_SLOTS {
        HOTBAR_SLOTS..INVENTORY_SLOTS
    } else {
        0..HOTBAR_SLOTS
    };
    let moved = insert(limit, &mut inventory.slots[range], &source);
    if moved == 0 {
        return Err("目标物品栏已满。");
    }
    if moved == source.quantity {
        inventory.slots[from] = None;
    } else {
        inventory.slots[from].as_mut().unwrap().quantity -= moved;
    }
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;
    fn item(name: &str, quantity: u32) -> InventoryEntry {
        InventoryEntry {
            instance: None,
            item_id: name.into(),
            quantity,
        }
    }
    fn count(bag: &PlayerInventory) -> u32 {
        bag.iter().map(|s| s.quantity).sum()
    }

    #[test]
    fn distinct_instances_swap_without_merging_or_splitting() {
        let mut bag = PlayerInventory::default();
        let tool = |n: u8| InventoryEntry {
            item_id: exa_protocol::CROWBAR.into(),
            quantity: 1,
            instance: Some(exa_protocol::ItemInstance {
                uuid: [n; 16],
                durability: 10,
            }),
        };
        assert_eq!(insert(1, &mut bag.slots, &tool(1)), 1);
        assert_eq!(insert(1, &mut bag.slots, &tool(2)), 1);
        move_stack(1, &mut bag, 0, 1, 1).unwrap();
        quick_move(1, &mut bag, 1).unwrap();
        assert_eq!(bag.slots[9], Some(tool(1)));
        assert_eq!(bag.slots[0], Some(tool(2)));
        assert_eq!(
            insert(
                1,
                &mut bag.slots,
                &InventoryEntry {
                    quantity: 2,
                    ..tool(3)
                }
            ),
            0
        );
        assert_eq!(count(&bag), 2);
    }

    #[test]
    fn per_definition_limit_applies_to_insert_merge_and_quick_move() {
        let mut bag = PlayerInventory::default();
        assert_eq!(insert(4, &mut bag.slots, &item("exa:sample", 7)), 7);
        move_stack(4, &mut bag, 0, 1, 3).unwrap();
        assert_eq!(bag.slots[1].as_ref().unwrap().quantity, 4);
        bag.slots[9] = Some(item("exa:sample", 2));
        quick_move(4, &mut bag, 0).unwrap();
        assert_eq!(bag.slots[9].as_ref().unwrap().quantity, 4);
        assert_eq!(bag.slots[10].as_ref().unwrap().quantity, 1);
        assert_eq!(count(&bag), 9);
    }

    #[test]
    fn split_merge_swap_and_quick_move_preserve_items() {
        let mut bag = PlayerInventory::default();
        assert_eq!(
            insert(ITEM_STACK_LIMIT, &mut bag.slots, &item("Supplies", 80)),
            80
        );
        assert_eq!(bag.slots[0].as_ref().unwrap().quantity, 64);
        assert_eq!(bag.slots[1].as_ref().unwrap().quantity, 16);
        move_stack(ITEM_STACK_LIMIT, &mut bag, 0, 9, 32).unwrap();
        assert_eq!(bag.slots[0].as_ref().unwrap().quantity, 32);
        assert_eq!(bag.slots[9].as_ref().unwrap().quantity, 32);
        move_stack(ITEM_STACK_LIMIT, &mut bag, 9, 1, 32).unwrap();
        assert!(bag.slots[9].is_none());
        assert_eq!(bag.slots[1].as_ref().unwrap().quantity, 48);
        move_stack(ITEM_STACK_LIMIT, &mut bag, 0, 1, 32).unwrap(); // Only available room is merged.
        assert_eq!(bag.slots[1].as_ref().unwrap().quantity, 64);
        assert_eq!(bag.slots[0].as_ref().unwrap().quantity, 16);
        bag.slots[10] = Some(item("Other", 4));
        move_stack(ITEM_STACK_LIMIT, &mut bag, 0, 10, 16).unwrap();
        assert_eq!(bag.slots[0].as_ref().unwrap().item_id, "Other");
        quick_move(ITEM_STACK_LIMIT, &mut bag, 1).unwrap();
        assert!(bag.slots[1].is_none());
        assert_eq!(bag.slots[10].as_ref().unwrap().quantity, 64);
        assert_eq!(count(&bag), 84);
    }

    #[test]
    fn invalid_moves_are_noops_and_full_inventory_accepts_nothing() {
        let mut bag = PlayerInventory::default();
        bag.slots[0] = Some(item("Supplies", 12));
        bag.slots[1] = Some(item("Other", 4));
        for (from, to, quantity) in [
            (0, 36, 1),
            (36, 0, 1),
            (0, 0, 1),
            (0, 2, 0),
            (0, 2, 13),
            (0, 1, 6),
            (2, 1, 1),
        ] {
            let before = bag.clone();
            assert!(move_stack(ITEM_STACK_LIMIT, &mut bag, from, to, quantity).is_err());
            assert_eq!(bag, before);
        }
        bag.slots.fill(Some(item("Supplies", 64)));
        let before = bag.clone();
        assert_eq!(
            insert(ITEM_STACK_LIMIT, &mut bag.slots, &item("Supplies", 1)),
            0
        );
        assert!(quick_move(ITEM_STACK_LIMIT, &mut bag, 0).is_err());
        assert_eq!(bag, before);
    }
}
