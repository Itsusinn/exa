//! Authority-only construction transaction, after spatial revalidation.
#[cfg(verus_keep_ghost)]
use exa_simulation::inventory::proof::*;
#[cfg(verus_keep_ghost)]
use vstd::{prelude::*, std_specs::btree::*};

use exa_protocol::{
    Equipment, EquipmentKind, InventoryEntry, PlayerInventory, MAX_EQUIPMENT, MAX_PIPE_ROUTE,
    PIPE_ITEM,
};
use std::collections::BTreeMap;

/* Return the actual cached reply by reference without cloning protocol data.
 * Origin Rust: <none; new executable code>
 */
#[cfg_attr(verus_keep_ghost, verus_verify)]
pub(super) enum Request<'a, T, C> {
    Invalid,
    Cached(&'a T),
    Old,
    New(C),
}

#[cfg_attr(verus_keep_ghost, verus_spec(r =>
    ensures
        (r is Invalid) == (id == 0 || id > i64::MAX),
        (r is New) == (0 < id <= i64::MAX && (last matches Some((n, _)) ==> n < id)),
        (r is Old) == (0 < id <= i64::MAX && (last matches Some((n, _)) && id < n)),
        (r is Cached) == (0 < id <= i64::MAX && (last matches Some((n, _)) && id == n)),
        r matches Request::New(c) ==> c == command,
        r matches Request::Cached(reply) ==> last == Some((id, reply)),
))]
pub(super) fn request<T, C>(id: u64, last: Option<(u64, &T)>, command: C) -> Request<'_, T, C> {
    if id == 0 || id > i64::MAX as u64 {
        return Request::Invalid;
    }
    match last {
        Some((n, reply)) if n == id => Request::Cached(reply),
        Some((n, _)) if id < n => Request::Old,
        _ => Request::New(command),
    }
}

#[cfg(verus_keep_ghost)]
verus! {
    pub(super) open spec fn pipes() -> Key { (PIPE_ITEM@, None) }

    pub(super) open spec fn unchanged_other(x: Slot, y: Slot) -> bool {
        if units(x, pipes()) == 0 { y == x } else {
            y matches Some(s) ==> x matches Some(t) && s.item_id == t.item_id
                && s.instance == t.instance && s.quantity <= t.quantity
        }
    }

    proof fn append_units(s: Slots, x: Slot)
        ensures total(s.push(x), pipes()) == total(s, pipes()) + units(x, pipes()),
    {
        prefix_unchanged(s, s.push(x), s.len());
    }

    proof fn prefix_unchanged(a: Slots, b: Slots, n: nat)
        requires n <= a.len(), n <= b.len(), forall|j: int| 0 <= j < n ==> a[j] == b[j],
        ensures prefix(a, n, pipes()) == prefix(b, n, pipes()),
        decreases n,
    {
        if n > 0 { prefix_unchanged(a, b, (n - 1) as nat); }
    }

    pub(super) open spec fn charged(a: Slots, b: Slots, n: int) -> bool {
        &&& a.len() == b.len()
        &&& total(a, pipes()) == total(b, pipes()) + n
        &&& valid(b)
        &&& forall|j: int| 0 <= j < a.len() ==> unchanged_other(a[j],#[trigger] b[j])
    }
}

/* Build the tentative inventory in slot order so a shortfall cannot affect the live bag.
 * Origin Rust: <none; new executable code>
 */
#[cfg_attr(verus_keep_ghost, verus_spec(r =>
    requires valid(slots@),
    ensures r.is_some() == (total(slots@, pipes()) >= n),
        r matches Some(v) ==> charged(slots@, v@, n as int),
))]
fn debit(slots: &[Option<InventoryEntry>], n: u32) -> Option<Vec<Option<InventoryEntry>>> {
    let mut out = Vec::with_capacity(slots.len());
    let mut left = n;
    #[cfg_attr(verus_keep_ghost, verus_spec(
        invariant
            out@.len() <= slots@.len(), left <= n, valid(slots@), valid(out@),
            prefix(slots@, out@.len(), pipes()) == total(out@, pipes()) + n - left,
            total(out@, pipes()) >= 0, left > 0 ==> total(out@, pipes()) == 0,
            forall|j: int| 0 <= j < out@.len() ==> unchanged_other(slots@[j],#[trigger] out@[j]),
        decreases slots@.len() - out@.len(),
    ))]
    while out.len() < slots.len() {
        let i = out.len();
        let next = match &slots[i] {
            None => None,
            Some(s) => {
                let take = if s.item_id.as_str() == PIPE_ITEM {
                    left.min(s.quantity)
                } else {
                    0
                };
                left -= take;
                if s.quantity == take {
                    None
                } else {
                    Some(InventoryEntry {
                        item_id: s.item_id.clone(),
                        quantity: s.quantity - take,
                        instance: s.instance,
                    })
                }
            }
        };
        #[cfg(verus_keep_ghost)]
        proof! {
            append_units(out@, next);
            assert(prefix(slots@, out@.len() + 1, pipes()) == prefix(slots@, out@.len(), pipes()) + units(slots@[i as int], pipes()));
        }
        out.push(next);
    }
    if left == 0 {
        Some(out)
    } else {
        None
    }
}

type Records = BTreeMap<u64, Equipment>;

#[cfg(verus_keep_ghost)]
verus! {
    pub(super) open spec fn row(a: Map<u64, Equipment>, b: Map<u64, Equipment>, ds: Seq<Equipment>, start: u64, lo: int, k: u64) -> bool {
        if start + lo <= k < start + ds.len() {
            b.contains_key(k) && b[k] == ds[k - start] && !a.contains_key(k)
        } else {
            b.contains_key(k) == a.contains_key(k) && (a.contains_key(k) ==> b[k] == a[k])
        }
    }
    pub(super) open spec fn placed(a: Map<u64, Equipment>, b: Map<u64, Equipment>, ds: Seq<Equipment>, start: u64, lo: int) -> bool {
        forall|k: u64| #[trigger] row(a, b, ds, start, lo, k)
    }
    pub(super) open spec fn ready(m: Map<u64, Equipment>, ds: Seq<Equipment>, start: u64, rev: u64) -> bool {
        forall|j: int| #![trigger ds[j]] 0 <= j < ds.len() ==> {
            let d = ds[j];
            &&& d.id == start + j && d.revision == rev + 1
            &&& d.kind == EquipmentKind::Pipe
            &&& !m.contains_key(d.id)
        }
    }
}
/* Keep all fallible checks before the first live table or inventory write.
 * Origin Rust: <none; new executable code>
 */
#[cfg_attr(verus_keep_ghost, verus_spec(r =>
    requires btree_map_wf(old(records)), valid(old(bag).slots@),
    ensures
        btree_map_wf(final(records)),
        r.is_ok() == (1 <= devices@.len() <= 32 && old(records)@.len() + devices@.len() <= MAX_EQUIPMENT
            && 0 < *old(start) && *old(start) + devices@.len() <= i64::MAX
            && *old(rev) < i64::MAX && old(bag).revision < i64::MAX
            && ready(old(records)@, devices@, *old(start), *old(rev))
            && total(old(bag).slots@, pipes()) >= devices@.len()),
        r.is_err() ==> final(records)@ == old(records)@ && *final(start) == *old(start)
            && *final(rev) == *old(rev) && *final(bag) == *old(bag),
        r.is_ok() ==> {
            &&& *final(start) == *old(start) + devices@.len() <= i64::MAX
            &&& *final(rev) == *old(rev) + 1 <= i64::MAX
            &&& final(bag).revision == old(bag).revision + 1 <= i64::MAX
            &&& final(bag).selected == old(bag).selected
            &&& charged(old(bag).slots@, final(bag).slots@, devices@.len() as int)
            &&& placed(old(records)@, final(records)@, devices@, *old(start), 0)
        },
))]
pub(super) fn commit(
    records: &mut Records,
    start: &mut u64,
    rev: &mut u64,
    bag: &mut PlayerInventory,
    devices: Vec<Equipment>,
) -> Result<(), &'static str> {
    #[cfg(verus_keep_ghost)]
    proof_decl! { broadcast use group_btree_axioms; }

    let n = devices.len();
    if n == 0 || n > MAX_PIPE_ROUTE || records.len() > MAX_EQUIPMENT - n {
        return Err("管路长度或设备数量超出上限。");
    }
    if *start == 0 || *start > i64::MAX as u64 - n as u64 {
        return Err("设备标识已耗尽。");
    }
    if *rev >= i64::MAX as u64 {
        return Err("inventory revision exhausted");
    }
    let mut i = 0;
    #[cfg_attr(verus_keep_ghost, verus_spec(
        invariant
            i <= n == devices@.len(), *start + n <= i64::MAX, *rev < i64::MAX, btree_map_wf(records),
            forall|j: int| #![trigger devices@[j]] 0 <= j < i ==> {
                let d = devices@[j];
                &&& d.id == *start + j && d.revision == *rev + 1
                &&& d.kind == EquipmentKind::Pipe
                &&& !records@.contains_key(d.id)
            },
        decreases n - i,
    ))]
    while i < n {
        let d = &devices[i];
        if d.id != *start + i as u64
            || d.revision != *rev + 1
            || !matches!(d.kind, EquipmentKind::Pipe)
            || records.contains_key(&d.id)
        {
            #[cfg(verus_keep_ghost)]
            proof! { assert(!ready(records@, devices@, *start, *rev)); }
            return Err("管段位置或接头无效。");
        }
        i += 1;
    }
    let Some(slots) = debit(&bag.slots, n as u32) else {
        return Err("背包中的管道数量不足，未放置任何管段。");
    };
    if bag.revision >= i64::MAX as u64 {
        return Err("inventory revision exhausted");
    }
    #[cfg(verus_keep_ghost)]
    proof_decl! { let ghost batch = devices@; }
    let mut devices = devices;
    #[cfg_attr(verus_keep_ghost, verus_spec(
        invariant
            i == devices@.len() <= batch.len() == n, *start + n <= i64::MAX,
            devices@ == batch.take(devices@.len() as int), btree_map_wf(records),
            ready(old(records)@, batch, *start, *rev),
            placed(old(records)@, records@, batch, *start, devices@.len() as int),
        decreases devices@.len(),
    ))]
    while i > 0 {
        i -= 1;
        let d = devices.pop().unwrap();
        #[cfg(verus_keep_ghost)]
        proof! { assert(devices@ =~= batch.take(devices@.len() as int)); assert(d == batch[devices@.len() as int]); }
        #[cfg(verus_keep_ghost)]
        proof_decl! { let ghost m = records@; }
        records.insert(d.id, d);
        #[cfg(verus_keep_ghost)]
        proof! {
            let k = devices@.len() as int;
            assert(d.id == *start + k);
            assert(records@ == m.insert(d.id, d));
            assert(placed(old(records)@, m, batch, *start, k + 1));
            assert(!old(records)@.contains_key(d.id));
            assert forall|id: u64| #[trigger] row(old(records)@, records@, batch, *start, k, id) by {
                assert(row(old(records)@, m, batch, *start, k + 1, id));
            }
            assert(placed(old(records)@,records@,batch,*start,k));
        }
    }
    *rev += 1;
    *start += n as u64;
    bag.slots = slots;
    bag.revision += 1;
    Ok(())
}
