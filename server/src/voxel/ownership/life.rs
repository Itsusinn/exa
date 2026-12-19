use super::*;

/* Keep an empty settlement distinct from a repeated death without creating an empty bag.
 * Origin Rust: <none; new executable code>
 */
#[cfg_attr(verus_keep_ghost, verus_verify)]
pub(crate) enum Settlement {
    AlreadyDead,
    Empty,
    Drop(Vec<InventoryEntry>),
}

#[cfg(verus_keep_ghost)]
verus! {
    // Compact only the occupied slots, in original hotbar/backpack order.
    pub open spec fn packed(s: Slots, n: nat) -> Seq<InventoryEntry>
        decreases n,
    {
        if n == 0 { Seq::empty() }
        else {
            let prev = packed(s, (n - 1) as nat);
            match s[n - 1] {
                Some(item) => prev.push(item),
                None => prev,
            }
        }
    }

    pub open spec fn empty(s: Slots) -> bool {
        forall|i: int| 0 <= i < s.len() ==> #[trigger] s[i] == None
    }
}

/* Move each occupied slot once. Iterator flattening has no usable sequence contract.
 * Origin Rust: <none; new executable code>
 */
#[cfg_attr(verus_keep_ghost, verus_spec(r =>
    requires old(bag).slots@.len() == INVENTORY_SLOTS,
    ensures
        final(life).generation == old(life).generation,
        r is AlreadyDead == old(life).died_at.is_some(),
        old(life).died_at.is_some() ==> *final(life) == *old(life) && same_bag(*old(bag), *final(bag)),
        old(life).died_at.is_none() ==> {
            &&& final(life).died_at == Some(clock)
            &&& final(bag).slots@.len() == INVENTORY_SLOTS && empty(final(bag).slots@)
            &&& final(bag).revision == 0 && final(bag).selected == 0
            &&& (r is Empty) == empty(old(bag).slots@)
            &&& r matches Settlement::Drop(items) ==> {
                &&& 0 < items@.len() <= INVENTORY_SLOTS
                &&& forall|k: Key| #[trigger] stock(items@, k) == total(old(bag).slots@, k)
                &&& valid(old(bag).slots@) ==> (forall|j: int| 0 <= j < items@.len() ==>
                        valid_slot(Some(#[trigger] items@[j])))
                &&& items@ == packed(old(bag).slots@, INVENTORY_SLOTS as nat)
            }
        },
))]
pub(crate) fn end_life(
    life: &mut CharacterLife,
    bag: &mut PlayerInventory,
    clock: WorldClock,
) -> Settlement {
    if life.died_at.is_some() {
        return Settlement::AlreadyDead;
    }
    life.died_at = Some(clock);
    bag.revision = 0;
    bag.selected = 0;
    let mut items = Vec::new();
    let mut i = 0;
    #[cfg_attr(verus_keep_ghost, verus_spec(
        invariant
            i <= bag.slots@.len() == INVENTORY_SLOTS,
            old(bag).slots@.len() == INVENTORY_SLOTS,
            bag.revision == 0, bag.selected == 0,
            items@ == packed(old(bag).slots@, i as nat),
            items@.len() <= i,
            forall|k: Key| #[trigger] stock(items@, k) == prefix(old(bag).slots@, i as nat, k),
            valid(old(bag).slots@) ==> (forall|j: int| 0 <= j < items@.len() ==>
                valid_slot(Some(#[trigger] items@[j]))),
            (items@.len() == 0) == (forall|j: int| 0 <= j < i ==> #[trigger] old(bag).slots@[j] == None),
            forall|j: int| 0 <= j < INVENTORY_SLOTS ==> #[trigger] bag.slots@[j] ==
                if j < i { None } else { old(bag).slots@[j] },
        decreases INVENTORY_SLOTS - i,
    ))]
    while i < bag.slots.len() {
        #[cfg(verus_keep_ghost)]
        proof_decl! { let ghost before = items@; }
        if let Some(item) = bag.slots[i].take() {
            items.push(item);
            #[cfg(verus_keep_ghost)]
            proof! { append(before, item); }
        }
        i += 1;
    }
    if items.is_empty() {
        Settlement::Empty
    } else {
        Settlement::Drop(items)
    }
}

/* The same eligibility gate runs before world queries and at the actual commit.
 * Origin Rust: <none; new executable code>
 */
#[cfg_attr(verus_keep_ghost, verus_spec(r =>
    ensures
        r.is_some() == (life.died_at.is_some() && life.generation == generation && generation < u32::MAX),
        r matches Some(n) ==> n == generation + 1,
))]
pub(crate) fn successor(life: CharacterLife, generation: u32) -> Option<u32> {
    if life.died_at.is_none() || life.generation != generation {
        return None;
    }
    generation.checked_add(1)
}

/* The world supplies only a fresh identity and durability. Fix the definition and quantity here.
 * Origin Rust: <none; new executable code>
 */
#[cfg_attr(verus_keep_ghost, verus_spec(r =>
    ensures r.item_id@ == CROWBAR@, r.quantity == 1, r.instance == Some(instance),
))]
pub(crate) fn starter(instance: ItemInstance) -> InventoryEntry {
    InventoryEntry {
        item_id: CROWBAR.to_string(),
        quantity: 1,
        instance: Some(instance),
    }
}

/* Check the generation and install the one supplied starter in the same transition.
 * Origin Rust: <none; new executable code>
 */
#[cfg_attr(verus_keep_ghost, verus_spec(r =>
    requires old(bag).slots@.len() == INVENTORY_SLOTS,
        old(life).died_at.is_some() ==> empty(old(bag).slots@),
    ensures
        r.is_some() == (old(life).died_at.is_some() && old(life).generation == generation && generation < u32::MAX),
        r.is_none() ==> *final(life) == *old(life) && same_bag(*old(bag), *final(bag)),
        r matches Some(n) ==> {
            &&& n == old(life).generation + 1
            &&& final(life).generation == n && final(life).died_at.is_none()
            &&& final(bag).revision == old(bag).revision && final(bag).selected == old(bag).selected
            &&& final(bag).slots@[0] matches Some(tool) && {
                &&& tool.item_id@ == CROWBAR@ && tool.quantity == 1 && tool.instance == Some(instance)
                &&& final(bag).slots@ == old(bag).slots@.update(0, Some(tool))
                &&& forall|k: Key| #[trigger] total(final(bag).slots@, k) ==
                    total(old(bag).slots@, k) + units(Some(tool), k)
            }
        },
))]
pub(crate) fn new_character(
    life: &mut CharacterLife,
    bag: &mut PlayerInventory,
    generation: u32,
    instance: ItemInstance,
) -> Option<u32> {
    let next = successor(*life, generation)?;
    *life = CharacterLife {
        generation: next,
        died_at: None,
    };
    bag.slots[0] = Some(starter(instance));
    #[cfg(verus_keep_ghost)]
    proof! { write(old(bag).slots@, bag.slots@, 0); }
    Some(next)
}
