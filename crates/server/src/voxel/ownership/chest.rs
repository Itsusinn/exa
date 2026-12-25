use super::*;
use exa_simulation::inventory::insert_target;

/* Carry both observed revisions and the transfer fields into the atomic operation.
 * Origin Rust: <none; new executable code>
 */
#[cfg_attr(verus_keep_ghost, verus_verify)]
pub(crate) struct Transfer {
    pub revision: u64,
    pub inventory_revision: u64,
    pub slot: u8,
    pub target: Option<u8>,
    pub quantity: u32,
    pub deposit: bool,
}

#[cfg(verus_keep_ghost)]
verus! {

pub open spec fn valid_chest(x: Stacks) -> bool {
    &&& x.len() <= CONTAINER_SLOTS
    &&& forall|i: int| 0 <= i < x.len() ==> {
        &&& 1 <= (#[trigger] x[i]).quantity <= CONTAINER_STACK_LIMIT
        &&& x[i].instance.is_some() ==> x[i].quantity == 1
    }
}

pub open spec fn destination(x: Stacks, item: InventoryEntry, j: int) -> bool {
    &&& 0 <= j <= x.len()
    &&& forall|k: int| 0 <= k < j ==> !compatible(#[trigger] x[k], item)
    &&& j < x.len() ==> compatible(x[j], item)
}

pub open spec fn fits(x: Stacks, j: int, n: u32) -> bool {
    if j == x.len() { j < CONTAINER_SLOTS } else { x[j].quantity + n <= CONTAINER_STACK_LIMIT }
}

pub open spec fn deposit_blocked(a: Slots, x: Stacks, i: int, n: u32) -> bool {
    i >= a.len() || match a[i] {
        None => true,
        Some(item) => item.quantity < n || exists|j: int|
            #[trigger] destination(x, item, j) && !fits(x, j, n),
    }
}

// With a valid source and target, a rejection needs a witness: even after
// the two-pass V2 insert runs to exhaustion, some of the request remains.
pub(crate) open spec fn withdrawal_blocked(a: Slots, x: Stacks, t: Transfer, limit: u32) -> bool {
    let i = t.slot as int;
    ||| i >= x.len()
    ||| x[i].quantity < t.quantity
    ||| t.target matches Some(j) && j >= a.len()
    ||| exists|trial: Slots, moved: u32| moved < t.quantity &&
        #[trigger] attempted(a, x, t, limit, trial, moved)
}

pub(crate) open spec fn attempted(a: Slots, x: Stacks, t: Transfer, limit: u32, trial: Slots, moved: u32) -> bool {
    inserted(a, trial, InventoryEntry { quantity: t.quantity, ..x[t.slot as int] }, limit,
        match t.target { Some(j) => j as int, None => 0 },
        match t.target { Some(j) => j + 1, None => a.len() as int }, moved)
}

pub open spec fn deposited(a: Slots, x: Stacks, b: Slots, y: Stacks, i: int, n: u32) -> bool {
    &&& 0 <= i < a.len()
    &&& a[i] matches Some(item) && {
        &&& b == a.update(i, b[i])
        &&& remaining(item, b[i], n as int)
        &&& exists|j: int| {
            &&& #[trigger] destination(x, item, j)
            &&& fits(x, j, n)
            &&& y == if j == x.len() {
                x.push(InventoryEntry { quantity: n, ..item })
            } else {
                x.update(j, InventoryEntry { quantity: (x[j].quantity + n) as u32, ..x[j] })
            }
        }
    }
}

pub(crate) open spec fn withdrawn(a: Slots, x: Stacks, b: Slots, y: Stacks, t: Transfer, limit: u32) -> bool {
    let i = t.slot as int;
    let n = t.quantity;
    &&& i < x.len()
    &&& n <= x[i].quantity
    &&& t.target matches Some(j) ==> j < a.len()
    &&& attempted(a, x, t, limit, b, n)
    &&& y == if n == x[i].quantity { x.remove(i) }
        else { x.update(i, InventoryEntry { quantity: (x[i].quantity - n) as u32, ..x[i] }) }
}

}

/* Find the first compatible stack without relying on Iterator::position contracts.
 * Origin Rust: <none; new executable code>
 */
#[cfg_attr(verus_keep_ghost, verus_spec(j =>
    ensures destination(items@, *item, j as int),
))]
fn find_stack(items: &[InventoryEntry], item: &InventoryEntry) -> usize {
    let mut j = 0;
    #[cfg_attr(verus_keep_ghost, verus_spec(
        invariant
            j <= items@.len(),
            forall|k: int| 0 <= k < j ==> !compatible(#[trigger] items@[k], *item),
        decreases items@.len() - j,
    ))]
    while j < items.len() {
        if items[j].stacks_with(item) {
            return j;
        }
        j += 1;
    }
    j
}

/* All rejection paths precede the first write. No clone is needed for deposits.
 * Origin Rust: <none; new executable code>
 */
#[cfg_attr(verus_keep_ghost, verus_spec(r =>
    requires valid(old(slots)@), valid_chest(old(items)@), 1 <= n <= CONTAINER_STACK_LIMIT,
    ensures
        valid(final(slots)@), valid_chest(final(items)@),
        final(slots)@.len() == old(slots)@.len(),
        balanced(old(slots)@, old(items)@, final(slots)@, final(items)@),
        r.is_err() ==> final(slots)@ == old(slots)@ && final(items)@ == old(items)@,
        r.is_err() ==> deposit_blocked(old(slots)@, old(items)@, i as int, n),
        r.is_ok() ==> deposited(old(slots)@, old(items)@, final(slots)@, final(items)@, i as int, n),
))]
fn deposit(
    slots: &mut [Option<InventoryEntry>],
    items: &mut Vec<InventoryEntry>,
    i: usize,
    n: u32,
) -> Result<(), &'static str> {
    if i >= slots.len() {
        return Err("源槽位为空或无效。");
    }
    let Some(source) = &slots[i] else {
        return Err("源槽位为空或无效。");
    };
    if source.quantity < n {
        return Err("物品数量不足。");
    }
    let j = find_stack(items, source);
    if j == items.len() {
        if j >= CONTAINER_SLOTS {
            return Err("箱子已满（24 格，工具独占一格）。");
        }
        items.push(InventoryEntry {
            item_id: source.item_id.clone(),
            instance: source.instance,
            quantity: n,
        });
        #[cfg(verus_keep_ghost)]
        proof! { append(old(items)@, items@[j as int]); }
    } else {
        if items[j].quantity + n > CONTAINER_STACK_LIMIT {
            return Err("箱子已满（24 格，工具独占一格）。");
        }
        items[j].quantity += n;
        #[cfg(verus_keep_ghost)]
        proof! {
            assert(items@ =~= old(items)@.update(j as int, items@[j as int]));
            change(old(items)@, j as int, items@[j as int]);
        }
    }
    if source.quantity == n {
        slots[i] = None;
    } else {
        slots[i].as_mut().unwrap().quantity -= n;
    }
    #[cfg(verus_keep_ghost)]
    proof! {
        assert(slots@ =~= old(slots)@.update(i as int, slots@[i as int]));
        write(old(slots)@, slots@, i as int);
    }
    Ok(())
}

/* Vec::clone cannot establish equality of non-Copy entries in Verus.
 * Origin Rust: <none; new executable code>
 */
#[cfg_attr(verus_keep_ghost, verus_spec(r =>
    ensures r@ == slots@,
))]
fn copy_slots(slots: &[Option<InventoryEntry>]) -> Vec<Option<InventoryEntry>> {
    let mut copy = Vec::with_capacity(slots.len());
    #[cfg_attr(verus_keep_ghost, verus_spec(
        invariant
            copy@.len() <= slots@.len(),
            forall|j: int| 0 <= j < copy@.len() ==> #[trigger] copy@[j] == slots@[j],
        decreases slots@.len() - copy@.len(),
    ))]
    while copy.len() < slots.len() {
        let Some(s) = &slots[copy.len()] else {
            copy.push(None);
            continue;
        };
        copy.push(Some(InventoryEntry {
            item_id: s.item_id.clone(),
            instance: s.instance,
            quantity: s.quantity,
        }));
    }
    #[cfg(verus_keep_ghost)]
    proof! { assert(copy@ =~= slots@); }
    copy
}

/* A partial insert is discarded with the scratch slots. Only a full insert debits the chest.
 * Origin Rust: <none; new executable code>
 */
#[cfg_attr(verus_keep_ghost, verus_spec(r =>
    requires valid(old(slots)@), valid_chest(old(items)@), 1 <= t.quantity <= CONTAINER_STACK_LIMIT,
    ensures
        valid(final(slots)@), valid_chest(final(items)@),
        final(slots)@.len() == old(slots)@.len(),
        balanced(old(slots)@, old(items)@, final(slots)@, final(items)@),
        r.is_err() ==> final(slots)@ == old(slots)@ && final(items)@ == old(items)@,
        r.is_err() ==> withdrawal_blocked(old(slots)@, old(items)@, *t, limit),
        r.is_ok() ==> withdrawn(old(slots)@, old(items)@, final(slots)@, final(items)@, *t, limit),
))]
fn withdraw(
    slots: &mut Vec<Option<InventoryEntry>>,
    items: &mut Vec<InventoryEntry>,
    t: &Transfer,
    limit: u32,
) -> Result<(), &'static str> {
    let i = t.slot as usize;
    if i >= items.len() {
        return Err("箱内物品已不存在。");
    }
    let source = &items[i];
    if source.quantity < t.quantity {
        return Err("物品数量不足。");
    }
    let item = InventoryEntry {
        quantity: t.quantity,
        item_id: source.item_id.clone(),
        instance: source.instance,
    };
    let mut copy = copy_slots(slots);
    let moved = insert_target(limit, &mut copy, &item, t.target)?;
    if moved != t.quantity {
        #[cfg(verus_keep_ghost)]
        proof! { assert(attempted(slots@, items@, *t, limit, copy@, moved)); }
        return Err("物品栏空间不足或目标物品不同。");
    }
    *slots = copy;
    if source.quantity == t.quantity {
        items.remove(i);
        #[cfg(verus_keep_ghost)]
        proof! { change(old(items)@, i as int, item); }
    } else {
        items[i].quantity -= t.quantity;
        #[cfg(verus_keep_ghost)]
        proof! {
            assert(items@ =~= old(items)@.update(i as int, items@[i as int]));
            change(old(items)@, i as int, items@[i as int]);
        }
    }
    Ok(())
}

/* Keep optimistic version checks and both increments inside the verified commit.
 * Origin Rust: <none; new executable code>
 */
#[cfg_attr(verus_keep_ghost, verus_spec(r =>
    requires valid(old(bag).slots@), valid_chest(old(chest).items@),
    ensures
        final(chest).position == old(chest).position,
        final(bag).selected == old(bag).selected,
        final(bag).slots@.len() == old(bag).slots@.len(),
        valid(final(bag).slots@), valid_chest(final(chest).items@),
        balanced(old(bag).slots@, old(chest).items@, final(bag).slots@, final(chest).items@),
        r.is_err() ==> {
            &&& {
                ||| t.revision != old(chest).revision || t.inventory_revision != old(bag).revision
                ||| t.revision >= i64::MAX || t.inventory_revision >= i64::MAX
                ||| !(1 <= t.quantity <= CONTAINER_STACK_LIMIT)
                ||| if t.deposit {
                    deposit_blocked(old(bag).slots@, old(chest).items@, t.slot as int, t.quantity)
                } else {
                    withdrawal_blocked(old(bag).slots@, old(chest).items@, t, limit)
                }
            }
            &&& same_bag(*old(bag), *final(bag))
            &&& final(chest).items@ == old(chest).items@
            &&& final(chest).revision == old(chest).revision
        },
        r.is_ok() ==> {
            &&& t.revision == old(chest).revision < i64::MAX
            &&& t.inventory_revision == old(bag).revision < i64::MAX
            &&& 1 <= t.quantity <= CONTAINER_STACK_LIMIT
            &&& final(bag).revision == old(bag).revision + 1
            &&& final(chest).revision == old(chest).revision + 1
            &&& if t.deposit {
                deposited(old(bag).slots@, old(chest).items@, final(bag).slots@, final(chest).items@,
                    t.slot as int, t.quantity)
            } else {
                withdrawn(old(bag).slots@, old(chest).items@, final(bag).slots@, final(chest).items@, t, limit)
            }
        },
))]
pub(crate) fn transfer(
    bag: &mut PlayerInventory,
    chest: &mut ContainerSnapshot,
    t: Transfer,
    limit: u32,
) -> Result<(), &'static str> {
    if t.revision != chest.revision {
        return Err("箱子内容已变化，请重试。");
    }
    if t.inventory_revision != bag.revision {
        return Err("物品栏已变化，请重试。");
    }
    if t.quantity == 0 || t.quantity > CONTAINER_STACK_LIMIT {
        return Err("无效物品或数量。");
    }
    if chest.revision >= i64::MAX as u64 {
        return Err("container revision exhausted");
    }
    if bag.revision >= i64::MAX as u64 {
        return Err("inventory revision exhausted");
    }
    if t.deposit {
        deposit(
            &mut bag.slots,
            &mut chest.items,
            t.slot as usize,
            t.quantity,
        )?;
    } else {
        withdraw(&mut bag.slots, &mut chest.items, &t, limit)?;
    }
    bag.revision += 1;
    chest.revision += 1;
    Ok(())
}
