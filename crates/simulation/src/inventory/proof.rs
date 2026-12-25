//! Ghost contracts over the actual model slots. No second executable inventory.
use super::*;
use exa_model::item::ItemInstance;

verus! {

pub type Slot = Option<InventoryEntry>;
pub type Slots = Seq<Slot>;

// None counts every item with this definition ID. Some counts only this exact
// instance (all UUID bytes and durability), including when tools share an ID.
pub type Key = (Seq<char>, Option<ItemInstance>);

pub open spec fn matches_key(item: InventoryEntry, key: Key) -> bool {
    item.item_id@ == key.0 && (key.1.is_none() || item.instance == key.1)
}

pub open spec fn units(slot: Slot, key: Key) -> int {
    match slot {
        Some(s) if matches_key(s, key) => s.quantity as int,
        _ => 0,
    }
}

pub open spec fn prefix(s: Slots, n: nat, key: Key) -> int
    decreases n,
{
    if n == 0 { 0 } else { prefix(s, (n - 1) as nat, key) + units(s[n - 1], key) }
}

pub open spec fn total(s: Slots, key: Key) -> int {
    prefix(s, s.len(), key)
}

proof fn prefix_write(s: Slots, i: int, x: Slot, n: nat, key: Key)
    requires 0 <= i < s.len(), n <= s.len(),
    ensures prefix(s.update(i, x), n, key) == prefix(s, n, key)
        + if i < n { units(x, key) - units(s[i], key) } else { 0 },
    decreases n,
{
    if n > 0 {
        prefix_write(s, i, x, (n - 1) as nat, key);
    }
}

pub proof fn write(before: Slots, after: Slots, i: int)
    requires 0 <= i < before.len(), after == before.update(i, after[i]),
    ensures forall|key: Key| #[trigger] total(after, key) ==
        total(before, key) + units(after[i], key) - units(before[i], key),
{
    assert forall|key: Key| #[trigger] total(after, key) ==
        total(before, key) + units(after[i], key) - units(before[i], key) by {
        prefix_write(before, i, after[i], before.len(), key);
    }
}

pub open spec fn valid_slot(x: Slot) -> bool {
    x matches Some(e) ==> {
        &&& 1 <= e.quantity <= ITEM_STACK_LIMIT
        &&& e.instance.is_some() ==> e.quantity == 1
    }
}

pub open spec fn valid(s: Slots) -> bool {
    forall|i: int| 0 <= i < s.len() ==> valid_slot(#[trigger] s[i])
}

pub open spec fn compatible(a: InventoryEntry, b: InventoryEntry) -> bool {
    a.instance.is_none() && b.instance.is_none() && a.item_id@ == b.item_id@
}

// Only empty slots or compatible stacks may gain items. Other definitions
// keep their own limits; limit belongs to the incoming definition alone.
pub open spec fn grows(a: Slot, b: Slot, item: InventoryEntry, limit: u32) -> bool {
    a == b || (b matches Some(y) && {
        &&& y.item_id@ == item.item_id@
        &&& y.instance == item.instance
        &&& y.quantity <= limit
        &&& a matches Some(x) ==> compatible(x, item) && x.quantity < y.quantity
    })
}

pub open spec fn no_merge(x: Slot, item: InventoryEntry, limit: u32) -> bool {
    x matches Some(e) ==> !compatible(e, item) || e.quantity >= limit
}

pub open spec fn accepted(before: Slots, after: Slots, item: InventoryEntry, count: int) -> bool {
    forall|key: Key| #[trigger] total(after, key) == total(before, key)
        + if matches_key(item, key) { count } else { 0 }
}

pub open spec fn inserted(before: Slots, after: Slots, item: InventoryEntry, limit: u32,
                          start: int, end: int, count: u32) -> bool {
    let cap = if limit < ITEM_STACK_LIMIT { limit } else { ITEM_STACK_LIMIT };
    let rejected = item.instance.is_some() && (item.quantity != 1 || limit != 1);
    &&& after.len() == before.len()
    &&& valid(after)
    &&& count <= item.quantity
    &&& (rejected || cap == 0) ==> count == 0
    &&& count == 0 ==> after == before
    &&& accepted(before, after, item, count as int)
    &&& ordered(before, after, item, cap, start, end)
    &&& forall|i: int| 0 <= i < after.len() ==> {
        &&& grows(before[i], #[trigger] after[i], item, cap)
        &&& !(start <= i < end) ==> after[i] == before[i]
        &&& start <= i < end && !rejected && cap > 0 && count < item.quantity ==>
            after[i].is_some() && no_merge(after[i], item, cap)
    }
}

pub open spec fn conserved(before: Slots, after: Slots) -> bool {
    forall|key: Key| #[trigger] total(after, key) == total(before, key)
}

pub open spec fn transition(a: PlayerInventory, b: PlayerInventory, ok: bool) -> bool {
    &&& b.selected == a.selected
    &&& b.revision == a.revision
    &&& b.slots@.len() == a.slots@.len()
    &&& valid(b.slots@)
    &&& conserved(a.slots@, b.slots@)
    &&& !ok ==> b.slots@ == a.slots@
}

pub open spec fn remaining(item: InventoryEntry, slot: Slot, moved: int) -> bool {
    &&& 0 < moved <= item.quantity
    &&& if moved == item.quantity {
        slot.is_none()
    } else {
        slot == Some(InventoryEntry { quantity: (item.quantity - moved) as u32, ..item })
    }
}

pub open spec fn moved_stack(a: Slots, b: Slots, from: int, to: int, n: u32, limit: u32) -> bool {
    &&& 0 <= from < a.len()
    &&& 0 <= to < a.len()
    &&& from != to
    &&& forall|i: int| 0 <= i < a.len() && i != from && i != to ==> #[trigger] b[i] == a[i]
    &&& a[from] matches Some(src) && {
        &&& 0 < n <= src.quantity <= limit
        &&& match a[to] {
            Some(dst) if !compatible(src, dst) => {
                &&& n == src.quantity
                &&& b[from] == a[to]
                &&& b[to] == a[from]
            },
            target => {
                let space = match target {
                    Some(dst) => limit - dst.quantity,
                    None => limit as int,
                };
                let moved = if n < space { n as int } else { space };
                &&& remaining(src, b[from], moved)
                &&& grows(target, b[to], src, limit)
                &&& b[to] matches Some(y) && y.quantity == limit - space + moved
            },
        }
    }
}

pub proof fn pair_conserves(a: Slots, b: Slots, from: int, to: int)
    requires
        0 <= from < a.len(), 0 <= to < a.len(), from != to, a.len() == b.len(),
        forall|j: int| 0 <= j < a.len() && j != from && j != to ==> #[trigger] b[j] == a[j],
        forall|k: Key| #[trigger] units(b[from], k) + units(b[to], k)
            == units(a[from], k) + units(a[to], k),
    ensures conserved(a, b),
{
    let mid = a.update(from, b[from]);
    assert(b =~= mid.update(to, b[to]));
    write(a, mid, from);
    write(mid, b, to);
}

pub open spec fn quick_transfer(a: Slots, b: Slots, from: int, limit: u32) -> bool {
    &&& 0 <= from < a.len()
    &&& a[from] matches Some(src) && {
        let left = match b[from] { None => 0int, Some(e) => e.quantity as int };
        &&& remaining(src, b[from], src.quantity - left)
        &&& if from < HOTBAR_SLOTS {
            ordered(a, b, src, limit, HOTBAR_SLOTS as int, a.len() as int)
        } else {
            ordered(a, b, src, limit, 0, HOTBAR_SLOTS as int)
        }
        &&& forall|i: int| 0 <= i < a.len() && i != from ==> {
            &&& grows(a[i], #[trigger] b[i], src, limit)
            &&& (i < HOTBAR_SLOTS <==> from < HOTBAR_SLOTS) ==> b[i] == a[i]
            &&& (i < HOTBAR_SLOTS <==> from >= HOTBAR_SLOTS) && left > 0 ==>
                b[i].is_some() && no_merge(b[i], src, limit)
        }
    }
}

pub open spec fn can_move(a: Slots, from: int, to: int, n: u32, limit: u32) -> bool {
    &&& 0 <= from < a.len()
    &&& 0 <= to < a.len()
    &&& from != to
    &&& a[from] matches Some(src) && {
        &&& 0 < n <= src.quantity <= limit
        &&& match a[to] {
            Some(dst) if compatible(src, dst) => dst.quantity < limit,
            Some(_) => n == src.quantity,
            None => true,
        }
    }
}

pub open spec fn quick_blocked(a: Slots, from: int, limit: u32) -> bool {
    0 <= from < a.len() && limit > 0 ==> (a[from] matches Some(src) ==>
        (src.instance.is_none() || limit == 1) ==>
            forall|i: int| 0 <= i < a.len() && (i < HOTBAR_SLOTS <==> from >= HOTBAR_SLOTS)
                ==> (#[trigger] a[i]).is_some() && no_merge(a[i], src, limit))
}

// Before opening an empty slot, exhaust every merge and earlier empty slot.
// Before merging, exhaust earlier compatible stacks.
pub open spec fn ordered(a: Slots, b: Slots, item: InventoryEntry, cap: u32,
                         start: int, end: int) -> bool {
    forall|i: int, j: int| start <= i < end && start <= j < end && a[j] != #[trigger] b[j] ==> {
        &&& (a[j].is_none() || i < j) && a[i].is_some() ==> no_merge(#[trigger] b[i], item, cap)
        &&& a[j].is_none() && i < j ==> b[i].is_some() && no_merge(b[i], item, cap)
    }
}

}
