//! Conservation for dense chest and remains vectors, using the same keys as V2.
use super::*;

verus! {

pub type Stacks = Seq<InventoryEntry>;

pub open spec fn stock(s: Stacks, k: Key) -> int
    decreases s.len(),
{
    if s.len() == 0 { 0 }
    else { stock(s.drop_last(), k) + units(Some(s.last()), k) }
}

pub open spec fn balanced(a: Slots, x: Stacks, b: Slots, y: Stacks) -> bool {
    forall|k: Key| #[trigger] total(b, k) + #[trigger] stock(y, k) == total(a, k) + stock(x, k)
}

pub proof fn append(s: Stacks, item: InventoryEntry)
    ensures forall|k: Key| #[trigger] stock(s.push(item), k) == stock(s, k) + units(Some(item), k),
{
    assert(s.push(item).drop_last() =~= s);
}

pub proof fn change(s: Stacks, i: int, item: InventoryEntry)
    requires 0 <= i < s.len(),
    ensures
        forall|k: Key| #[trigger] stock(s.remove(i), k) == stock(s, k) - units(Some(s[i]), k),
        forall|k: Key| #[trigger] stock(s.update(i, item), k) ==
            stock(s, k) - units(Some(s[i]), k) + units(Some(item), k),
    decreases s.len(),
{
    assert(s =~= s.drop_last().push(s.last()));
    append(s.drop_last(), s.last());
    if i == s.len() - 1 {
        assert(s.remove(i) =~= s.drop_last());
        assert(s.update(i, item) =~= s.drop_last().push(item));
        append(s.drop_last(), item);
    } else {
        change(s.drop_last(), i, item);
        assert(s.remove(i) =~= s.drop_last().remove(i).push(s.last()));
        assert(s.update(i, item) =~= s.drop_last().update(i, item).push(s.last()));
        append(s.drop_last().remove(i), s.last());
        append(s.drop_last().update(i, item), s.last());
    }
}

}
