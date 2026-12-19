#[cfg(verus_keep_ghost)]
use vstd::prelude::*;

use exa_protocol::CHUNK_EDGE;

#[cfg(verus_keep_ghost)]
verus! {
    pub(super) open spec fn base(v: i32) -> int { (v as int / 16) * 16 }
    pub(super) open spec fn offset(v: i32) -> int { v as int % 16 }
    pub(super) open spec fn index(p: [i32;3]) -> int {
        offset(p[0]) + 16 * (offset(p[2]) + 16 * offset(p[1]))
    }

    proof fn unique(p: [i32;3], q: [i32;3])
        requires
            base(p[0]) == base(q[0]), base(p[1]) == base(q[1]), base(p[2]) == base(q[2]),
            index(p) == index(q),
        ensures p == q,
    {
        assert(p =~= q);
    }
}

/* Expand array mapping to share the exact signed decomposition.
 * Origin Rust: <none; new executable code>
 */

#[cfg_attr(verus_keep_ghost, verus_spec(r =>
    ensures r.0 == base(v), r.0 as int % 16 == 0,
        r.1 == offset(v), r.1 < 16, r.0 + r.1 == v,
))]
fn split(v: i32) -> (i32, usize) {
    // Translate by a multiple of 16 before taking unsigned remainder.
    let biased = (v as i64 - i32::MIN as i64) as u32;
    let local = biased % CHUNK_EDGE as u32;
    #[cfg(verus_keep_ghost)]
    proof! {
        assert(CHUNK_EDGE == 16);
        assert(biased == v + 2147483648);
        assert(local == biased as int % 16);
        assert(local == offset(v));
    }
    (v - local as i32, local as usize)
}

#[cfg_attr(verus_keep_ghost, verus_spec(r =>
    ensures forall|i: int| 0 <= i < 3 ==> #[trigger] r[i] == base(p[i]),
))]
pub(super) fn origin(p: [i32; 3]) -> [i32; 3] {
    [split(p[0]).0, split(p[1]).0, split(p[2]).0]
}

#[cfg_attr(verus_keep_ghost, verus_spec(r => ensures r == index(p), r < 4096))]
pub(super) fn local_index(p: [i32; 3]) -> usize {
    let x = split(p[0]).1;
    let y = split(p[1]).1;
    let z = split(p[2]).1;
    x + 16 * (z + 16 * y)
}
