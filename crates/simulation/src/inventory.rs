//! Pure slot operations. Callers commit a validated copy atomically.
#[cfg(verus_keep_ghost)]
use vstd::prelude::*;

#[cfg(verus_keep_ghost)]
#[path = "inventory/proof.rs"]
pub mod proof;
#[cfg(verus_keep_ghost)]
use proof::*;

use exa_model::{
    item::ITEM_STACK_LIMIT, InventoryEntry, PlayerInventory, HOTBAR_SLOTS, INVENTORY_SLOTS,
};

/* Verus cannot infer equality for a derived non-Copy Clone.
 * Origin Rust: <none; new executable code>
 */
#[cfg_attr(verus_keep_ghost, verus_spec(returns *item))]
fn copy_stack(item: &InventoryEntry) -> InventoryEntry {
    InventoryEntry {
        item_id: item.item_id.clone(),
        quantity: item.quantity,
        instance: item.instance,
    }
}

#[cfg_attr(verus_keep_ghost, verus_spec(r =>
    requires valid(old(slots)@),
    ensures inserted(old(slots)@, final(slots)@, *item, limit, 0, old(slots)@.len() as int, r),
))]
pub fn insert(limit: u32, slots: &mut [Option<InventoryEntry>], item: &InventoryEntry) -> u32 {
    /* Use explicit bounds for both the full slice and the quick-move region. Verus lacks IterMut, Flatten and Filter contracts.
     * Origin Rust: if item.instance.is_some() && (item.quantity != 1 || limit != 1) {
     *     return 0;
     * }
     * let limit = limit.min(ITEM_STACK_LIMIT);
     * let mut left = item.quantity;
     * for slot in slots.iter_mut().flatten().filter(|s| s.stacks_with(item)) {
     *     let moved = left.min(limit.saturating_sub(slot.quantity));
     *     slot.quantity += moved;
     *     left -= moved;
     * }
     * for slot in slots.iter_mut().filter(|s| s.is_none()) {
     *     let moved = left.min(limit);
     *     if moved == 0 {
     *         break;
     *     }
     *     *slot = Some(InventoryEntry {
     *         quantity: moved,
     *         ..item.clone()
     *     });
     *     left -= moved;
     * }
     * item.quantity - left
     */
    insert_range(limit, slots, item, 0, slots.len())
}

/* Share the proven bounded scan with chest withdrawals without constructing a mutable subslice.
 * Origin Rust: <none; new executable code>
 */
#[cfg_attr(verus_keep_ghost, verus_spec(r =>
    requires valid(old(slots)@),
    ensures
        r.is_err() == (target matches Some(i) && i >= old(slots)@.len()),
        r.is_err() ==> final(slots)@ == old(slots)@,
        r matches Ok(n) ==> inserted(old(slots)@, final(slots)@, *item, limit,
            match target { Some(i) => i as int, None => 0 },
            match target { Some(i) => i + 1, None => old(slots)@.len() as int }, n),
))]
pub fn insert_target(
    limit: u32,
    slots: &mut [Option<InventoryEntry>],
    item: &InventoryEntry,
    target: Option<u8>,
) -> Result<u32, &'static str> {
    match target {
        Some(to) => {
            let i = to as usize;
            if i >= slots.len() {
                return Err("无效目标槽位。");
            }
            Ok(insert_range(limit, slots, item, i, i + 1))
        }
        None => Ok(insert(limit, slots, item)),
    }
}

/* Verus cannot index a mutable slice by a range. Both callers use this bounded two-pass scan.
 * Origin Rust: <none; new executable code>
 */
#[cfg_attr(verus_keep_ghost, verus_spec(r =>
    requires start <= end <= old(slots)@.len(), valid(old(slots)@),
    ensures inserted(old(slots)@, final(slots)@, *item, limit, start as int, end as int, r),
))]
fn insert_range(
    limit: u32,
    slots: &mut [Option<InventoryEntry>],
    item: &InventoryEntry,
    start: usize,
    end: usize,
) -> u32 {
    if item.instance.is_some() && (item.quantity != 1 || limit != 1) {
        return 0;
    }
    let limit = limit.min(ITEM_STACK_LIMIT);
    let mut left = item.quantity;
    let mut i = start;
    let mut empty = false;
    #[cfg_attr(verus_keep_ghost, verus_spec(
        invariant
            start <= i <= end <= slots@.len(),
            slots@.len() == old(slots)@.len(),
            left <= item.quantity,
            limit <= ITEM_STACK_LIMIT,
            item.instance.is_some() ==> item.quantity == 1 && limit == 1,
            valid(slots@),
            limit == 0 ==> left == item.quantity,
            left == item.quantity ==> slots@ == old(slots)@,
            ordered(old(slots)@, slots@, *item, limit, start as int, end as int),
            accepted(old(slots)@, slots@, *item, item.quantity - left),
            forall|j: int| 0 <= j < slots@.len() ==> {
                &&& grows(old(slots)@[j], #[trigger] slots@[j], *item, limit)
                &&& !(start <= j < end) ==> slots@[j] == old(slots)@[j]
                &&& left > 0 && start <= j < end && (empty || j < i)
                    ==> no_merge(slots@[j], *item, limit)
                &&& left > 0 && limit > 0 && empty && start <= j < i ==> slots@[j].is_some()
            },
        decreases (if empty { 0int } else { 1int }), end - i,
    ))]
    while left > 0 && (!empty || i < end) {
        if i == end {
            empty = true;
            i = start;
            continue;
        }
        #[cfg(verus_keep_ghost)]
        proof_decl! { let ghost before = slots@; }
        let moved = fill_slot(&mut slots[i], item, limit, left, empty);
        #[cfg(verus_keep_ghost)]
        proof! {
            assert(slots@ =~= before.update(i as int, slots@[i as int]));
            write(before, slots@, i as int);
        }
        left -= moved;
        i += 1;
    }
    item.quantity - left
}

/* Isolate a single mutable borrow so the scan can reason about one slot at a time.
 * Origin Rust: <none; new executable code>
 */
#[cfg_attr(verus_keep_ghost, verus_spec(r =>
    requires
        valid_slot(*old(slot)),
        limit <= ITEM_STACK_LIMIT,
        left <= item.quantity,
        item.instance.is_some() ==> item.quantity == 1 && limit == 1,
    ensures
        r <= left,
        limit == 0 ==> r == 0,
        r > 0 ==> old(slot).is_none() == empty,
        r == 0 ==> *final(slot) == *old(slot),
        valid_slot(*final(slot)),
        grows(*old(slot), *final(slot), *item, limit),
        r < left && (!empty || no_merge(*old(slot), *item, limit))
            ==> no_merge(*final(slot), *item, limit),
        r < left && empty && limit > 0 ==> final(slot).is_some(),
        forall|key: Key| #[trigger] units(*final(slot), key) == units(*old(slot), key)
            + if matches_key(*item, key) { r as int } else { 0 },
))]
fn fill_slot(
    slot: &mut Option<InventoryEntry>,
    item: &InventoryEntry,
    limit: u32,
    left: u32,
    empty: bool,
) -> u32 {
    if let Some(target) = slot {
        if !empty && target.stacks_with(item) {
            let moved = left.min(limit.saturating_sub(target.quantity));
            target.quantity += moved;
            return moved;
        }
    } else if empty {
        let moved = left.min(limit);
        if moved > 0 {
            *slot = Some(InventoryEntry {
                quantity: moved,
                ..copy_stack(item)
            });
        }
        return moved;
    }
    0
}

#[cfg_attr(verus_keep_ghost, verus_spec(r =>
    requires
        old(inventory).slots@.len() == INVENTORY_SLOTS,
        valid(old(inventory).slots@),
        limit <= ITEM_STACK_LIMIT,
    ensures
        transition(*old(inventory), *final(inventory), r.is_ok()),
        r.is_ok() == can_move(old(inventory).slots@, from as int, to as int, quantity, limit),
        r.is_ok() ==> moved_stack(old(inventory).slots@, final(inventory).slots@,
            from as int, to as int, quantity, limit),
))]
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
    /* Copy the checked entry explicitly because derived Clone has no contract.
     * Origin Rust: let source = inventory.slots[from].clone().ok_or("Source slot is empty.")?;
     */
    let source = match &inventory.slots[from] {
        Some(s) => copy_stack(s),
        None => return Err("源槽位为空。"),
    };
    if quantity > source.quantity || source.quantity > limit.min(ITEM_STACK_LIMIT) {
        return Err("物品数量不足。");
    }
    /* Verus does not support a guard on a mutable pattern binding.
     * Origin Rust: match &mut inventory.slots[to] {
     */
    match &inventory.slots[to] {
        Some(target) if target.stacks_with(&source) => {
            let moved = quantity.min(limit.saturating_sub(target.quantity));
            if moved == 0 {
                return Err("目标堆叠已满。");
            }
            /* Borrow mutably only after the match guard.
             * Origin Rust: target.quantity += moved;
             */
            inventory.slots[to].as_mut().unwrap().quantity += moved;
            inventory.slots[from].as_mut().unwrap().quantity -= moved;
        }
        Some(_) => {
            if quantity != source.quantity {
                return Err("拆分的物品不能交换不同物品。");
            }
            /* Move both original entries since vstd has no slice swap contract.
             * Origin Rust: inventory.slots.swap(from, to);
             */
            let moving = inventory.slots[from].take();
            inventory.slots[from] = inventory.slots[to].take();
            inventory.slots[to] = moving;
            #[cfg(verus_keep_ghost)]
            proof! {
                pair_conserves(old(inventory).slots@, inventory.slots@, from as int, to as int);
            }
            return Ok(());
        }
        None => {
            inventory.slots[to] = Some(InventoryEntry { quantity, ..source });
            inventory.slots[from].as_mut().unwrap().quantity -= quantity;
        }
    }
    /* The source is present on both paths and vstd lacks is_some_and.
     * Origin Rust: if inventory.slots[from]
     *     .as_ref()
     *     .is_some_and(|s| s.quantity == 0)
     * {
     */
    if inventory.slots[from].as_ref().unwrap().quantity == 0 {
        inventory.slots[from] = None;
    }
    #[cfg(verus_keep_ghost)]
    proof! {
        pair_conserves(old(inventory).slots@, inventory.slots@, from as int, to as int);
    }
    Ok(())
}

#[cfg_attr(verus_keep_ghost, verus_spec(r =>
    requires
        old(inventory).slots@.len() == INVENTORY_SLOTS,
        valid(old(inventory).slots@),
        limit <= ITEM_STACK_LIMIT,
    ensures
        transition(*old(inventory), *final(inventory), r.is_ok()),
        r.is_err() ==> quick_blocked(old(inventory).slots@, from as int, limit),
        r.is_ok() ==> quick_transfer(old(inventory).slots@, final(inventory).slots@,
            from as int, limit),
))]
pub fn quick_move(
    limit: u32,
    inventory: &mut PlayerInventory,
    from: usize,
) -> Result<(), &'static str> {
    if from >= INVENTORY_SLOTS {
        return Err("无效槽位。");
    }
    /* Copy the checked entry explicitly because derived Clone has no contract.
     * Origin Rust: let source = inventory.slots[from].clone().ok_or("Source slot is empty.")?;
     */
    let source = match &inventory.slots[from] {
        Some(s) => copy_stack(s),
        None => return Err("源槽位为空。"),
    };
    /* Use the verified range scan without a mutable range index.
     * Origin Rust: let range = if from < HOTBAR_SLOTS {
     *     HOTBAR_SLOTS..INVENTORY_SLOTS
     * } else {
     *     0..HOTBAR_SLOTS
     * };
     * let moved = insert(limit, &mut inventory.slots[range], &source);
     */
    let (start, end) = if from < HOTBAR_SLOTS {
        (HOTBAR_SLOTS, INVENTORY_SLOTS)
    } else {
        (0, HOTBAR_SLOTS)
    };
    let moved = insert_range(limit, inventory.slots.as_mut_slice(), &source, start, end);
    if moved == 0 {
        return Err("目标物品栏已满。");
    }
    #[cfg(verus_keep_ghost)]
    proof_decl! { let ghost filled = inventory.slots@; }
    if moved == source.quantity {
        inventory.slots[from] = None;
    } else {
        inventory.slots[from].as_mut().unwrap().quantity -= moved;
    }
    #[cfg(verus_keep_ghost)]
    proof! {
        assert(inventory.slots@ =~= filled.update(from as int, inventory.slots@[from as int]));
        write(filled, inventory.slots@, from as int);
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
            item_id: exa_model::item::CROWBAR.into(),
            quantity: 1,
            instance: Some(exa_model::item::ItemInstance {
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

    #[test]
    fn insert_fills_existing_stacks_before_holes_and_reports_the_exact_remainder() {
        let mut slots = [
            None,
            Some(item("岩石", 2)),
            Some(item("other", 64)),
            None,
            Some(item("岩石", 1)),
        ];
        let original = slots.clone();
        assert_eq!(insert(0, &mut slots, &item("岩石", 7)), 0);
        assert_eq!(insert(4, &mut slots, &item("岩石", 0)), 0);
        assert_eq!(insert(4, &mut [], &item("岩石", 7)), 0);
        assert_eq!(slots, original);
        for n in [1, 2, 3, 5, 6, 9, 10, 13, 14, u32::MAX] {
            slots = original.clone();
            let accepted = insert(4, &mut slots, &item("岩石", n));
            assert_eq!(accepted, n.min(13));
            assert_eq!(slots[2], original[2]);
            for (index, offset, base) in [(1, 0, 2), (4, 2, 1), (0, 5, 0), (3, 9, 0)] {
                let expected = (base + n.saturating_sub(offset).min(4)).min(4);
                assert!(
                    slots[index] == (expected > 0).then(|| item("岩石", expected)),
                    "Wrong stack in slot {index}"
                );
            }
        }
        let mut single = [None];
        assert_eq!(insert(u32::MAX, &mut single, &item("x", u32::MAX)), 64);
        assert_eq!(single[0], Some(item("x", 64)));
    }

    #[test]
    fn partial_quick_moves_cross_both_boundaries_and_leave_the_same_side_alone() {
        for (from, near, far) in [(8, 9, 35), (9, 0, 8)] {
            let mut bag = PlayerInventory {
                revision: 42,
                selected: 6,
                ..PlayerInventory::default()
            };
            bag.slots[near..=far].fill(Some(item("other", 64)));
            bag.slots[near] = Some(item("x", 3));
            bag.slots[far] = Some(item("x", 2));
            bag.slots[from] = Some(item("x", 4));
            let mut expected = bag.clone();
            expected.slots[from] = Some(item("x", 1));
            expected.slots[near] = Some(item("x", 4));
            expected.slots[far] = Some(item("x", 4));
            quick_move(4, &mut bag, from).unwrap();
            assert_eq!(bag, expected);
            assert!(
                quick_move(4, &mut bag, from) == Err("目标物品栏已满。"),
                "Missing full destination error"
            );
            assert!(
                quick_move(4, &mut bag, usize::MAX) == Err("无效槽位。"),
                "Missing invalid slot error"
            );
            assert_eq!(bag, expected);
        }
    }

    #[test]
    fn failed_moves_preserve_messages_and_all_inventory_fields() {
        let mut bag = PlayerInventory::default();
        bag.slots[0] = Some(item("x", 4));
        bag.slots[1] = Some(item("x", 4));
        bag.slots[2] = Some(item("y", 1));
        let original = bag.clone();
        for (from, to, n, error) in [
            (0, usize::MAX, 1, "无效槽位或数量。"),
            (0, 0, 1, "无效槽位或数量。"),
            (0, 2, 0, "无效槽位或数量。"),
            (3, 0, 1, "源槽位为空。"),
            (0, 1, u32::MAX, "物品数量不足。"),
            (0, 1, 1, "目标堆叠已满。"),
            (0, 2, 1, "拆分的物品不能交换不同物品。"),
        ] {
            assert_eq!(move_stack(4, &mut bag, from, to, n), Err(error));
            assert_eq!(bag, original);
        }
        assert!(
            quick_move(4, &mut bag, 3) == Err("源槽位为空。"),
            "Missing empty source error"
        );
        assert_eq!(bag, original);
    }

    #[test]
    fn worn_instances_of_one_definition_keep_distinct_durability() {
        let tool = |byte, durability| InventoryEntry {
            item_id: exa_model::item::CROWBAR.into(),
            quantity: 1,
            instance: Some(exa_model::item::ItemInstance {
                uuid: [byte; 16],
                durability,
            }),
        };
        let mut bag = PlayerInventory::default();
        bag.slots[35] = Some(tool(1, 3));
        bag.slots[0] = Some(tool(2, 87));
        let before = bag.clone();
        assert_eq!(insert(2, &mut bag.slots, &tool(3, 4)), 0);
        assert_eq!(bag, before);
        quick_move(1, &mut bag, 35).unwrap();
        move_stack(1, &mut bag, 1, 0, 1).unwrap();
        assert_eq!(bag.slots[0], Some(tool(1, 3)));
        assert_eq!(bag.slots[1], Some(tool(2, 87)));
        assert!(bag.slots[35].is_none());
        assert_eq!(count(&bag), 2);
    }
}
