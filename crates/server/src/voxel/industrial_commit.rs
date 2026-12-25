//! Admissions consume the result, so a rejected payload cannot be published.
//! The world owns topology tokens, floating point comparisons and the conservation audit.
#[cfg(verus_keep_ghost)]
use vstd::{prelude::*, std_specs::btree::*};

use exa_protocol::{Equipment, EquipmentReading};
use std::collections::BTreeMap;

/* Keep offline and stale global results out of the publication path.
 * Origin Rust: <none; new executable code>
 */
#[cfg_attr(verus_keep_ghost, verus_spec(r =>
    ensures r == if online { Some(completed) } else { None },
))]
pub(super) fn online_work<T>(online: bool, completed: Vec<T>) -> Option<Vec<T>> {
    if online {
        Some(completed)
    } else {
        None
    }
}

#[cfg_attr(verus_keep_ghost, verus_spec(r =>
    ensures r == if expected == revision { Some(result) } else { None },
))]
pub(super) fn at_revision<T>(expected: u64, revision: u64, result: T) -> Option<T> {
    if expected == revision {
        Some(result)
    } else {
        None
    }
}

#[cfg(verus_keep_ghost)]
verus! {
    pub(super) open spec fn fresh(ids: Seq<u64>, input: Seq<Equipment>, equal: Seq<bool>) -> bool {
        &&& ids.len() == input.len() == equal.len()
        &&& forall|j: int| 0 <= j < ids.len() ==> (#[trigger] input[j]).id == ids[j] && equal[j]
    }
}

/* Check every snapshot member against the authority list and the full native comparison.
 * Origin Rust: <none; new executable code>
 */
#[cfg_attr(verus_keep_ghost, verus_spec(r =>
    ensures r == if same_group && fresh(ids@, input@, equal@) { Some(result) } else { None },
))]
pub(super) fn current<T>(
    same_group: bool,
    ids: &[u64],
    input: &[Equipment],
    equal: &[bool],
    result: T,
) -> Option<T> {
    if !same_group || ids.len() != input.len() || input.len() != equal.len() {
        return None;
    }
    let mut i = 0;
    #[cfg_attr(verus_keep_ghost, verus_spec(
        invariant
            i <= ids@.len() == input@.len() == equal@.len(),
            forall|j: int| 0 <= j < i ==> (#[trigger] input@[j]).id == ids@[j] && equal@[j],
        decreases ids@.len() - i,
    ))]
    while i < ids.len() {
        if ids[i] != input[i].id || !equal[i] {
            #[cfg(verus_keep_ghost)]
            proof! { assert(!fresh(ids@, input@, equal@)); }
            return None;
        }
        i += 1;
    }
    Some(result)
}

#[cfg_attr(verus_keep_ghost, verus_spec(r =>
    ensures r == (ds@.len() == ids@.len() && forall|j: int| 0 <= j < ids@.len() ==> (#[trigger] ds@[j]).id == ids@[j]),
))]
fn in_order(ids: &[u64], ds: &[Equipment]) -> bool {
    if ds.len() != ids.len() {
        return false;
    }
    let mut i = 0;
    #[cfg_attr(verus_keep_ghost, verus_spec(
        invariant i <= ids@.len() == ds@.len(),
            forall|j: int| 0 <= j < i ==> (#[trigger] ds@[j]).id == ids@[j],
        decreases ids@.len() - i,
    ))]
    while i < ids.len() {
        if ds[i].id != ids[i] {
            return false;
        }
        i += 1;
    }
    true
}

type Records = BTreeMap<u64, Equipment>;
pub(super) type Outcome<L> = Result<(Vec<Equipment>, L), Vec<EquipmentReading>>;

#[cfg(verus_keep_ghost)]
verus! {
    pub(super) open spec fn members(m: Map<u64, Equipment>, ids: Seq<u64>) -> bool {
        &&& ids.no_duplicates()
        &&& forall|j: int| 0 <= j < ids.len() ==> m.contains_key(#[trigger] ids[j])
    }

    pub(super) open spec fn aligned<L>(ids: Seq<u64>, o: Outcome<L>) -> bool {
        match o {
            Ok((ds, _)) => ds@.len() == ids.len() && forall|j: int| 0 <= j < ids.len() ==> (#[trigger] ds@[j]).id == ids[j],
            Err(rs) => rs@.len() == ids.len(),
        }
    }

    pub(super) open spec fn update<L>(a: Map<u64, Equipment>, ids: Seq<u64>, o: Outcome<L>, j: int) -> Equipment {
        match o {
            Ok((ds, _)) => ds@[j],
            Err(rs) => Equipment { reading: Some(rs@[j]), ..a[ids[j]] },
        }
    }

    pub(super) open spec fn member<L>(a: Map<u64, Equipment>, b: Map<u64, Equipment>, ids: Seq<u64>, o: Outcome<L>, n: int, j: int) -> bool {
        b[ids[j]] == if j < n { a[ids[j]] } else { update(a, ids, o, j) }
    }

    pub(super) open spec fn published<L>(a: Map<u64, Equipment>, b: Map<u64, Equipment>, ids: Seq<u64>, o: Outcome<L>, n: int) -> bool {
        &&& b.dom() == a.dom()
        &&& forall|j: int| 0 <= j < ids.len() ==> #[trigger] member(a, b, ids, o, n, j)
        &&& forall|k: u64| a.contains_key(k) && !ids.contains(k) ==> #[trigger] b[k] == a[k]
    }
}

/* Apply a complete audited group or only its diagnostics. The ledger is opaque and moved intact.
 * Origin Rust: <none; new executable code>
 */
#[cfg_attr(verus_keep_ghost, verus_spec(r =>
    requires btree_map_wf(old(records)), members(old(records)@, ids@),
    ensures
        btree_map_wf(final(records)),
        r == (*old(revision) < i64::MAX && aligned(ids@, outcome)),
        !r ==> final(records)@ == old(records)@ && *final(ledger) == *old(ledger) && *final(revision) == *old(revision),
        r ==> {
            &&& *final(revision) == *old(revision) + 1 <= i64::MAX
            &&& published(old(records)@, final(records)@, ids@, outcome, 0)
            &&& *final(ledger) == match outcome { Ok((_, l)) => l, Err(_) => *old(ledger) }
        },
))]
pub(super) fn publish<L>(
    records: &mut Records,
    ids: &[u64],
    revision: &mut u64,
    ledger: &mut L,
    outcome: Outcome<L>,
) -> bool {
    #[cfg(verus_keep_ghost)]
    proof_decl! { broadcast use group_btree_axioms; }
    if *revision >= i64::MAX as u64 {
        return false;
    }
    #[cfg(verus_keep_ghost)]
    proof_decl! { let ghost original = outcome; }
    let (mut devices, mut readings, new_ledger) = match outcome {
        Ok((ds, l)) => {
            if !in_order(ids, &ds) {
                return false;
            }
            (ds, Vec::new(), Some(l))
        }
        Err(rs) => {
            if rs.len() != ids.len() {
                return false;
            }
            (Vec::new(), rs, None)
        }
    };
    let mut n = ids.len();
    #[cfg(verus_keep_ghost)]
    proof! {
        assert forall|j: int| 0 <= j < ids@.len() implies #[trigger] member(old(records)@, records@, ids@, outcome, n as int, j) by {}
    }
    #[cfg_attr(verus_keep_ghost, verus_spec(
        invariant
            n <= ids@.len(), original == outcome, btree_map_wf(records), members(old(records)@, ids@),
            match outcome {
                Ok((ds, _)) => new_ledger.is_some() && devices@ == ds@.take(n as int) && ds@.len() == ids@.len(),
                Err(rs) => new_ledger.is_none() && readings@ == rs@.take(n as int) && rs@.len() == ids@.len(),
            },
            published(old(records)@, records@, ids@, outcome, n as int),
        decreases n,
    ))]
    while n > 0 {
        n -= 1;
        let id = ids[n];
        #[cfg(verus_keep_ghost)]
        proof_decl! { let ghost before = records@; }
        #[cfg(verus_keep_ghost)]
        proof! {
            assert(member(old(records)@, before, ids@, outcome, n + 1, n as int));
            assert(before.contains_key(id));
        }
        if new_ledger.is_some() {
            let device = devices.pop().unwrap();
            records.insert(id, device);
            #[cfg(verus_keep_ghost)]
            proof! { if let Ok((ds, _)) = original { assert(devices@ =~= ds@.take(n as int)); } }
        } else {
            let reading = readings.pop().unwrap();
            records.get_mut(&id).unwrap().reading = Some(reading);
            #[cfg(verus_keep_ghost)]
            proof! { if let Err(rs) = original { assert(readings@ =~= rs@.take(n as int)); } }
        }
        #[cfg(verus_keep_ghost)]
        proof! {
            assert(records@ == before.insert(id, update(old(records)@, ids@, outcome, n as int)));
            assert(records@.dom() =~= before.dom());
            assert forall|j: int| 0 <= j < ids@.len() implies #[trigger] member(old(records)@, records@, ids@, outcome, n as int, j) by {
                assert(member(old(records)@, before, ids@, outcome, n + 1, j));
                if j != n { assert(ids@[j] != id); }
            }
            assert(ids@.contains(id));
        }
    }
    if let Some(l) = new_ledger {
        *ledger = l;
    }
    *revision += 1;
    true
}
