use super::*;

#[cfg(verus_keep_ghost)]
verus! {

// The output consists of the nonzero remainders of successive V2 inserts.
// The prefix witness fixes each source, per-definition limit, and receiver.
pub open spec fn collected(a: Slots, b: Slots, input: Stacks, output: Stacks,
                           limits: Seq<u32>, count: int) -> bool
    decreases input.len(),
{
    if input.len() == 0 {
        a == b && output.len() == 0 && count == 0
    } else {
        exists|prev: Slots, kept: Stacks, n: u32| {
            &&& collected(a, prev, input.drop_last(), kept, limits, count - n)
            &&& #[trigger] inserted(prev, b, input.last(), limits[input.len() - 1], 0, prev.len() as int, n)
            &&& output == #[trigger] keep(kept, input.last(), n)
        }
    }
}

pub open spec fn keep(kept: Stacks, item: InventoryEntry, n: u32) -> Stacks {
    if n == item.quantity { kept }
    else { kept.push(InventoryEntry { quantity: (item.quantity - n) as u32, ..item }) }
}

proof fn extend(a: Slots, prev: Slots, b: Slots, input: Stacks, kept: Stacks, output: Stacks,
                limits: Seq<u32>, count: int, n: u32)
    requires
        0 < input.len() <= limits.len(),
        collected(a, prev, input.drop_last(), kept, limits, count),
        inserted(prev, b, input.last(), limits[input.len() - 1], 0, prev.len() as int, n),
        output == if n == input.last().quantity { kept }
            else { kept.push(InventoryEntry { quantity: (input.last().quantity - n) as u32, ..input.last() }) },
    ensures collected(a, b, input, output, limits, count + n),
{
    assert(output == keep(kept, input.last(), n));
    assert(collected(a, prev, input.drop_last(), kept, limits, count + n - n));
}

}

/* Vec::retain_mut lacks a sequence contract. Keep the unprocessed suffix intact and remove only exhausted entries.
 * Origin Rust: <none; new executable code>
 */
#[cfg_attr(verus_keep_ghost, verus_spec(r =>
    requires
        valid(old(bag).slots@),
        old(items)@.len() == limits@.len() <= INVENTORY_SLOTS,
        forall|j: int| 0 <= j < old(items)@.len() ==> valid_slot(Some(#[trigger] old(items)@[j])),
    ensures
        r.is_err() == (old(bag).revision >= i64::MAX),
        final(bag).selected == old(bag).selected,
        valid(final(bag).slots@),
        final(bag).slots@.len() == old(bag).slots@.len(),
        balanced(old(bag).slots@, old(items)@, final(bag).slots@, final(items)@),
        r matches Ok(n) ==> collected(old(bag).slots@, final(bag).slots@, old(items)@, final(items)@, limits@, n as int),
        match r {
            Ok(n) if n > 0 => final(bag).revision == old(bag).revision + 1,
            _ => same_bag(*old(bag), *final(bag)) && final(items)@ == old(items)@,
        },
))]
pub(crate) fn collect(
    bag: &mut PlayerInventory,
    items: &mut Vec<InventoryEntry>,
    limits: &[u32],
) -> Result<u32, &'static str> {
    if bag.revision >= i64::MAX as u64 {
        return Err("inventory revision exhausted");
    }
    let mut moved = 0;
    let mut read = 0;
    let mut i = 0;
    #[cfg_attr(verus_keep_ghost, verus_spec(
        invariant
            i <= read <= limits@.len() == old(items)@.len() <= INVENTORY_SLOTS,
            i <= items@.len(),
            items@.len() - i == old(items)@.len() - read,
            items@.skip(i as int) == old(items)@.skip(read as int),
            forall|j: int| 0 <= j < old(items)@.len() ==> valid_slot(Some(#[trigger] old(items)@[j])),
            moved <= read * ITEM_STACK_LIMIT,
            valid(bag.slots@),
            bag.slots@.len() == old(bag).slots@.len(),
            bag.revision == old(bag).revision < i64::MAX,
            bag.selected == old(bag).selected,
            moved == 0 ==> bag.slots@ == old(bag).slots@ && items@ == old(items)@,
            balanced(old(bag).slots@, old(items)@, bag.slots@, items@),
            collected(old(bag).slots@, bag.slots@, old(items)@.take(read as int), items@.take(i as int), limits@, moved as int),
        decreases limits@.len() - read,
    ))]
    while read < limits.len() {
        #[cfg(verus_keep_ghost)]
        proof_decl! {
            let ghost before = items@;
            let ghost prev = bag.slots@;
            let ghost kept = items@.take(i as int);
            let ghost tail = items@.skip(i as int);
        }
        #[cfg(verus_keep_ghost)]
        proof! {
            assert(tail[0] == old(items)@.skip(read as int)[0]);
            assert(items@[i as int] == old(items)@[read as int]);
        }
        let n = insert(limits[read], &mut bag.slots, &items[i]);
        if n == items[i].quantity {
            items.remove(i);
            #[cfg(verus_keep_ghost)]
            proof! {
                change(before, i as int, before[i as int]);
                assert(items@.take(i as int) =~= kept);
            }
        } else {
            items[i].quantity -= n;
            #[cfg(verus_keep_ghost)]
            proof! {
                assert(items@ =~= before.update(i as int, items@[i as int]));
                change(before, i as int, items@[i as int]);
                assert(items@.take(i + 1) =~= kept.push(items@[i as int]));
                if n == 0 { assert(items@ =~= before); }
            }
            i += 1;
        }
        #[cfg(verus_keep_ghost)]
        proof! {
            assert(items@.skip(i as int) =~= tail.skip(1));
            assert(tail.skip(1) =~= old(items)@.skip(read + 1));
            let input = old(items)@.take(read + 1);
            assert(input.drop_last() =~= old(items)@.take(read as int));
            extend(old(bag).slots@, prev, bag.slots@, input, kept, items@.take(i as int), limits@, moved as int, n);
        }
        moved += n;
        read += 1;
    }
    #[cfg(verus_keep_ghost)]
    proof! {
        assert(items@.take(i as int) =~= items@);
        assert(old(items)@.take(read as int) =~= old(items)@);
    }
    if moved > 0 {
        bag.revision += 1;
    }
    Ok(moved)
}
