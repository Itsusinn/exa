//! Pure authority transitions. The world resolves reachability, definitions and identity.
#[cfg(verus_keep_ghost)]
use vstd::prelude::*;

#[cfg(verus_keep_ghost)]
use exa_simulation::inventory::proof::*;

use exa_protocol::*;
use exa_simulation::inventory::insert;

#[cfg(verus_keep_ghost)]
#[path = "ownership/proof.rs"]
mod proof;
#[cfg(verus_keep_ghost)]
use proof::*;

#[path = "ownership/chest.rs"]
mod chest;
pub(super) use chest::{transfer, Transfer};

#[path = "ownership/remains.rs"]
mod remains;
pub(super) use remains::collect;

#[path = "ownership/life.rs"]
mod life;
pub(super) use life::{end_life, new_character, starter, successor, Settlement};

#[cfg(verus_keep_ghost)]
verus! {
    pub open spec fn same_bag(a: PlayerInventory, b: PlayerInventory) -> bool {
        a.slots@ == b.slots@ && a.revision == b.revision && a.selected == b.selected
    }
}

/* The world uses the removed record for logging only after successful insertion.
 * Origin Rust: <none; new executable code>
 */
#[cfg_attr(verus_keep_ghost, verus_spec(r =>
    requires valid(old(bag).slots@), index < old(items)@.len(),
    ensures
        r.is_err() == (old(bag).revision >= i64::MAX),
        final(bag).selected == old(bag).selected,
        r matches Ok(None) ==> inserted(old(bag).slots@, final(bag).slots@,
            InventoryEntry { item_id: old(items)@[index as int].item_id,
                instance: old(items)@[index as int].instance, quantity: 1 },
            limit, 0, old(bag).slots@.len() as int, 0),
        match r {
            Ok(Some(item)) => {
                &&& item == old(items)@[index as int]
                &&& final(items)@ == old(items)@.remove(index as int)
                &&& final(bag).revision == old(bag).revision + 1
                &&& inserted(old(bag).slots@, final(bag).slots@,
                    InventoryEntry { item_id: item.item_id, instance: item.instance, quantity: 1 },
                    limit, 0, old(bag).slots@.len() as int, 1)
            },
            _ => same_bag(*final(bag), *old(bag)) && final(items)@ == old(items)@,
        },
))]
pub(super) fn pickup(
    bag: &mut PlayerInventory,
    items: &mut Vec<GroundItem3d>,
    index: usize,
    limit: u32,
) -> Result<Option<GroundItem3d>, &'static str> {
    if bag.revision >= i64::MAX as u64 {
        return Err("inventory revision exhausted");
    }
    let item = &items[index];
    let entry = InventoryEntry {
        instance: item.instance,
        item_id: item.item_id.clone(),
        quantity: 1,
    };
    if insert(limit, &mut bag.slots, &entry) == 0 {
        return Ok(None);
    }
    bag.revision += 1;
    Ok(Some(items.remove(index)))
}
