use vstd::arithmetic::div_mod::{lemma_fundamental_div_mod, lemma_fundamental_div_mod_converse};
use vstd::prelude::*;

use super::CELLS;

verus! {

pub open spec fn width(n: usize, disk: bool) -> usize {
    if !disk && n <= 2 { 1 } else if !disk && n <= 4 { 2 }
    else if !disk && n <= 8 { 3 } else if n <= 16 { 4 }
    else if n <= 32 { 5 } else if n <= 64 { 6 } else if n <= 128 { 7 } else { 8 }
}

pub open spec fn fits(b: usize, n: usize) -> bool {
    &&& 1 <= b <= 8
    &&& n <= (1u64 << b)
    &&& n <= 256
}

pub open spec fn slots(b: usize) -> int { 64int / b as int }

pub open spec fn size(b: usize) -> int { 1 + (CELLS - 1) / slots(b) }

pub open spec fn used(w: int, b: usize) -> int {
    let left = CELLS - w * slots(b);
    if left < slots(b) { left } else { slots(b) }
}

pub open spec fn clear(word: u64, end: int) -> bool {
    end == 64 || word >> (end as usize) == 0
}

pub open spec fn field(word: u64, offset: int, b: usize) -> u64 {
    (word >> (offset as usize)) & (((1u64 << b) - 1) as u64)
}

pub open spec fn at(data: Seq<u64>, i: int, b: usize) -> u64 {
    field(data[i / slots(b)], (i % slots(b)) * b, b)
}

pub open spec fn padded(data: Seq<u64>, b: usize) -> bool {
    forall|w: int| 0 <= w < data.len() ==> clear(#[trigger] data[w], used(w, b) * b)
}

pub open spec fn bounded(xs: Seq<u8>, n: usize) -> bool {
    xs.len() == CELLS && forall|i: int| 0 <= i < CELLS ==> #[trigger] xs[i] < n
}

pub proof fn layout(b: usize)
    requires 1 <= b <= 8,
    ensures
        8 <= slots(b) <= 64, slots(b) * b <= 64,
        64 <= size(b) <= 512,
        (size(b) - 1) * slots(b) < CELLS <= size(b) * slots(b),
        1 <= (1u64 << b) <= 256,
{
    assert(1 <= (1u64 << b) <= 256) by(bit_vector) requires 1 <= b <= 8;
    lemma_fundamental_div_mod(64, b as int);
    let p = slots(b);
    assert(8 <= p <= 64 && p * b <= 64) by(nonlinear_arith)
        requires 1 <= b <= 8, b * p <= 64 < b * p + b;
    lemma_fundamental_div_mod(CELLS - 1, p);
    let n = size(b);
    assert(64 <= n <= 512 && (n - 1) * p < CELLS <= n * p) by(nonlinear_arith)
        requires 8 <= p <= 64, p * (n - 1) < 4096 <= p * (n - 1) + p, CELLS == 4096;
}

pub proof fn word_bounds(w: int, b: usize)
    requires 1 <= b <= 8, 0 <= w < size(b),
    ensures
        0 <= w * slots(b) < CELLS,
        1 <= used(w, b) <= slots(b),
        w * slots(b) + used(w, b) <= CELLS,
        1 <= used(w, b) * b <= 64,
{
    layout(b);
    let p = slots(b);
    assert(0 <= w * p <= (size(b) - 1) * p) by(nonlinear_arith)
        requires 0 <= w < size(b), 0 < p;
    span(used(w, b) - 1, b);
}

pub proof fn span(j: int, b: usize)
    requires 1 <= b <= 8, 0 <= j < slots(b),
    ensures 0 <= j * b < (j + 1) * b <= 64,
{
    layout(b);
    assert(0 <= j * b < (j + 1) * b <= slots(b) * b) by(nonlinear_arith)
        requires 0 <= j < slots(b), 1 <= b;
}

pub proof fn locate(i: int, b: usize)
    requires 1 <= b <= 8, 0 <= i < CELLS,
    ensures
        0 <= i / slots(b) < size(b),
        0 <= i % slots(b) < used(i / slots(b), b) <= slots(b),
        i == (i / slots(b)) * slots(b) + i % slots(b),
        0 <= (i % slots(b)) * b < 64,
{
    layout(b);
    let p = slots(b);
    lemma_fundamental_div_mod(i, p);
    let w = i / p;
    assert(w * p == p * w) by(nonlinear_arith);
    assert(w < size(b)) by(nonlinear_arith)
        requires w * p < CELLS <= size(b) * p, p > 0;
    span(i % p, b);
}

pub proof fn slot_index(w: int, j: int, b: usize)
    requires 1 <= b <= 8, 0 <= w < size(b), 0 <= j < used(w, b),
    ensures
        0 <= w * slots(b) + j < CELLS,
        (w * slots(b) + j) / slots(b) == w,
        (w * slots(b) + j) % slots(b) == j,
{
    word_bounds(w, b);
    lemma_fundamental_div_mod_converse(w * slots(b) + j, slots(b), w, j);
}

proof fn insert(x: u64, v: u64, off: usize, b: usize)
    requires 1 <= b <= 8, off + b <= 64, x >> off == 0, v < (1u64 << b),
    ensures
        field(x | (v << off), off as int, b) == v,
        clear(x | (v << off), off + b),
{
    assert(((x | (v << off)) >> off) & (((1u64 << b) - 1) as u64) == v)
        by(bit_vector) requires 1 <= b <= 8, off + b <= 64, x >> off == 0, v < (1u64 << b);
    if off + b < 64 {
        assert((x | (v << off)) >> ((off + b) as usize) == 0)
            by(bit_vector) requires 1 <= b <= 8, off + b < 64, x >> off == 0, v < (1u64 << b);
    }
}

proof fn preserve(x: u64, v: u64, off: usize, prior: usize, b: usize)
    requires 1 <= b <= 8, prior + b <= off < 64,
    ensures field(x | (v << off), prior as int, b) == field(x, prior as int, b),
{
    assert((((x | (v << off)) >> prior) & (((1u64 << b) - 1) as u64))
        == ((x >> prior) & (((1u64 << b) - 1) as u64)))
        by(bit_vector) requires 1 <= b <= 8, prior + b <= off < 64;
}

pub open spec fn prefix(x: u64, xs: Seq<u8>, start: int, j: int, b: usize) -> bool {
    &&& clear(x, j * b)
    &&& forall|k: int| 0 <= k < j ==> field(x, k * b, b) == #[trigger] xs[start + k]
}

pub proof fn append(x: u64, xs: Seq<u8>, start: int, j: int, b: usize)
    requires 1 <= b <= 8, 0 <= start, start + j < xs.len(),
        0 <= j < slots(b), prefix(x, xs, start, j, b), xs[start + j] < (1u64 << b),
    ensures prefix(x | ((xs[start + j] as u64) << ((j * b) as usize)), xs, start, j + 1, b),
{
    span(j, b);
    let off = (j * b) as usize;
    let v = xs[start + j] as u64;
    assert((j + 1) * b == j * b + b) by(nonlinear_arith);
    insert(x, v, off, b);
    assert forall|k: int| 0 <= k < j + 1 implies
        field(x | (v << off), k * b, b) == #[trigger] xs[start + k] by {
        if k < j {
            assert(0 <= k * b && k * b + b <= j * b) by(nonlinear_arith)
                requires 0 <= k < j, b > 0;
            preserve(x, v, off, (k * b) as usize, b);
        }
    }
}

}
