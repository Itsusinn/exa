//! V4 production sources and V11's bitfield format, compiled only by Verus.
#[path = "../crates/server/src/chunk_data/codec.rs"]
pub mod codec;
#[path = "../crates/simulation/src/palette.rs"]
pub mod palette;
#[path = "../crates/server/src/chunk_data/codec_tests/repack.rs"]
mod repack;

use vest_lib::prelude::*;

use codec::{represents, valid};
use palette::{proof::*, CELLS};

verus! {

// Keep padding in place until refinement. Discarding it in unpack would
// identify distinct inputs before the reserved bits can be checked.
type Fields = (Seq<u8>, u64);
type Word = Bits<U64Le, Fields, Seq<u8>>;

spec fn high(x: u64, end: int) -> u64 {
    if end == 64 { 0 } else { (x >> (end as usize)) << (end as usize) }
}

spec fn split(x: u64, b: usize, c: int) -> Fields {
    (Seq::new(c as nat, |j: int| field(x, j * b, b) as u8), high(x, c * b))
}

spec fn build(xs: Seq<u8>, b: usize, c: int) -> u64
    decreases c,
{
    if c <= 0 { 0 } else {
        build(xs, b, c - 1) | ((xs[c - 1] as u64) << (((c - 1) * b) as usize))
    }
}

spec fn legal(xs: Seq<u8>, n: usize, c: int) -> bool {
    xs.len() == c && forall|j: int| 0 <= j < c ==> #[trigger] xs[j] < n
}

spec fn format(n: usize, b: usize, c: int) -> Word {
    Bits {
        repr: U64Le,
        unpack: |x: u64| split(x, b, c),
        pack: |t: Fields| build(t.0, b, c) | t.1,
        refinement: |t: Fields| t.1 == 0 && legal(t.0, n, c),
        ctor: |t: Fields| t.0,
        dtor: |xs: Seq<u8>| (xs, 0u64),
        consistent: |xs: Seq<u8>| legal(xs, n, c),
    }
}

proof fn upper(x: u64, end: usize)
    requires end <= 64,
    ensures (high(x, end as int) == 0) == clear(x, end as int),
{
    if end < 64 {
        assert((((x >> end) << end) == 0) == (x >> end == 0))
            by(bit_vector) requires end < 64;
    }
}

proof fn digit(x: u64, off: usize, b: usize)
    requires 1 <= b <= 8, off + b <= 64,
    ensures
        field(x, off as int, b) <= 255,
        (x ^ high(x, off as int)) | (field(x, off as int, b) << off)
            == x ^ high(x, off + b),
{
    assert(((x >> off) & (((1u64 << b) - 1) as u64)) <= 255)
        by(bit_vector) requires 1 <= b <= 8;
    let end = (off + b) as usize;
    assert(high(x, off + b) == (x >> end) << end) by {
        if end == 64 {
            assert((x >> end) << end == 0) by(bit_vector) requires end == 64;
        }
    }
    assert(((x ^ ((x >> off) << off)) | (((x >> off) & (((1u64 << b) - 1) as u64)) << off))
        == (x ^ ((x >> end) << end)))
        by(bit_vector) requires 1 <= b <= 8, off + b == end <= 64;
}

// Recover every input word, including invalid indices and nonzero padding.
proof fn recover(x: u64, xs: Seq<u8>, b: usize, c: int)
    requires
        1 <= b <= 8, 0 <= c <= slots(b), c <= xs.len(),
        forall|j: int| 0 <= j < c ==> #[trigger] xs[j] == field(x, j * b, b) as u8,
    ensures build(xs, b, c) == x ^ high(x, c * b),
    decreases c,
{
    if c == 0 {
        assert(x ^ ((x >> 0usize) << 0usize) == 0) by(bit_vector);
    } else {
        recover(x, xs, b, c - 1);
        span(c - 1, b);
        assert(c * b == (c - 1) * b + b) by(nonlinear_arith);
        digit(x, ((c - 1) * b) as usize, b);
        assert(xs[c - 1] == field(x, (c - 1) * b, b));
    }
}

proof fn populate(xs: Seq<u8>, n: usize, b: usize, c: int)
    requires fits(b, n), 0 <= c <= slots(b), c <= xs.len(),
        forall|j: int| 0 <= j < c ==> #[trigger] xs[j] < n,
    ensures prefix(build(xs, b, c), xs, 0, c, b),
    decreases c,
{
    if c == 0 {
        assert(0u64 >> 0usize == 0) by(bit_vector);
    } else {
        populate(xs, n, b, c - 1);
        append(build(xs, b, c - 1), xs, 0, c - 1, b);
    }
}

proof fn recover_word(x: u64, n: usize, b: usize, c: int)
    requires fits(b, n), 1 <= c <= slots(b),
    ensures
        (format(n, b, c).pack)((format(n, b, c).unpack)(x)) == x,
{
    span(c - 1, b);
    let t = split(x, b, c);
    recover(x, t.0, b, c);
    let end = (c * b) as usize;
    assert(((x ^ ((x >> end) << end)) | ((x >> end) << end)) == x)
        by(bit_vector);
    assert(((x ^ 0u64) | 0u64) == x) by(bit_vector);
}

proof fn inverse(n: usize, b: usize, c: int)
    requires fits(b, n), 1 <= c <= slots(b),
    ensures format(n, b, c).unambiguous(), format(n, b, c).nonmal_inv(),
{
    let fmt = format(n, b, c);
    span(c - 1, b);
    let end = (c * b) as usize;
    assert forall|x: u64| U64Le.consistent(x) implies
        (fmt.pack)(#[trigger] (fmt.unpack)(x)) == x by {
        recover_word(x, n, b, c);
    }
    assert forall|u: Fields| (#[trigger] (fmt.consistent)((fmt.ctor)(u)) && (fmt.refinement)(u))
        implies (fmt.unpack)((fmt.pack)(u)) == u by {
        populate(u.0, n, b, c);
        let y = build(u.0, b, c);
        assert((y | 0u64) == y) by(bit_vector);
        upper(y, end);
        assert forall|j: int| 0 <= j < c implies split(y, b, c).0[j] == #[trigger] u.0[j] by {
            assert(field(y, j * b, b) == u.0[0 + j]);
        }
        assert(split(y, b, c).0 =~= u.0);
    }
}

proof fn word(x: u64, n: usize, b: usize, c: int)
    requires fits(b, n), 1 <= c <= slots(b),
    ensures ({
        let fmt = format(n, b, c);
        let xs = split(x, b, c).0;
        let bytes = U64Le.spec_serialize(x);
        &&& bytes.len() == 8
        &&& fmt.spec_parse(bytes) == if clear(x, c * b) && legal(xs, n, c) {
            Some((8int, xs))
        } else { None }
        &&& clear(x, c * b) && legal(xs, n, c) ==> fmt.spec_serialize(xs) == bytes
    }),
{
    let fmt = format(n, b, c);
    let xs = split(x, b, c).0;
    inverse(n, b, c);
    span(c - 1, b);
    upper(x, (c * b) as usize);
    U64Le.theorem_serialize_parse_roundtrip(x);
    if clear(x, c * b) && legal(xs, n, c) {
        fmt.theorem_serialize_parse_roundtrip(xs);
        let input = U64Le.spec_serialize(x);
        let output = fmt.spec_serialize(xs);
        fmt.lemma_parse_non_malleable(input, output);
        assert(input[0..8] =~= input);
        assert(output[0..8] =~= output);
    }
}

// This is a logical byte view only. rkyv already supplies the u64 values.
spec fn accepts(data: Seq<u64>, n: usize) -> bool {
    let b = width(n, true);
    &&& 1 <= n <= 256
    &&& if n == 1 { data.len() == 0 } else {
        &&& data.len() == size(b)
        &&& forall|w: int| 0 <= w < data.len() ==>
            format(n, b, used(w, b)).spec_parse(U64Le.spec_serialize(#[trigger] data[w])).is_some()
    }
}

proof fn dimensions(n: usize)
    requires 2 <= n <= 256,
    ensures fits(width(n, true), n),
{
    assert(1u64 << 4 == 16 && 1u64 << 5 == 32 && 1u64 << 6 == 64
        && 1u64 << 7 == 128 && 1u64 << 8 == 256) by(bit_vector);
}

proof fn entries(data: Seq<u64>, w: int, b: usize)
    requires 1 <= b <= 8, data.len() == size(b), 0 <= w < data.len(),
    ensures ({
        let xs = split(data[w], b, used(w, b)).0;
        &&& xs.len() == used(w, b)
        &&& forall|j: int| 0 <= j < used(w, b) ==>
            #[trigger] xs[j] == at(data, w * slots(b) + j, b)
    }),
{
    word_bounds(w, b);
    let xs = split(data[w], b, used(w, b)).0;
    assert forall|j: int| 0 <= j < used(w, b) implies
        #[trigger] xs[j] == at(data, w * slots(b) + j, b) by {
        slot_index(w, j, b);
        span(j, b);
        assert((j + 1) * b == j * b + b) by(nonlinear_arith);
        digit(data[w], (j * b) as usize, b);
    }
}

// unpack's exact success condition, including malformed words and wrong lengths.
proof fn acceptance(data: Seq<u64>, n: usize)
    ensures valid(data, n) == accepts(data, n),
{
    let b = width(n, true);
    if 2 <= n <= 256 && data.len() == size(b) {
        dimensions(n);
        let ghost ok = |w: int| format(n, b, used(w, b)).spec_parse(
            U64Le.spec_serialize(data[w])).is_some();
        assert forall|w: int| 0 <= w < data.len() implies
            #[trigger] ok(w) == (clear(data[w], used(w, b) * b)
                && legal(split(data[w], b, used(w, b)).0, n, used(w, b))) by {
            word_bounds(w, b);
            word(data[w], n, b, used(w, b));
        }
        if valid(data, n) {
            assert forall|w: int| 0 <= w < data.len() implies
                format(n, b, used(w, b)).spec_parse(U64Le.spec_serialize(#[trigger] data[w])).is_some() by {
                assert(clear(data[w], used(w, b) * b));
                entries(data, w, b);
                let xs = split(data[w], b, used(w, b)).0;
                assert forall|j: int| 0 <= j < used(w, b) implies #[trigger] xs[j] < n by {
                    slot_index(w, j, b);
                    assert(at(data, w * slots(b) + j, b) < n);
                }
                assert(ok(w));
            }
        }
        if accepts(data, n) {
            assert forall|w: int| 0 <= w < data.len() implies
                clear(#[trigger] data[w], used(w, b) * b) by { assert(ok(w)); }
            assert forall|i: int| 0 <= i < CELLS implies #[trigger] at(data, i, b) < n by {
                locate(i, b);
                let w = i / slots(b);
                entries(data, w, b);
                assert(ok(w));
                assert(split(data[w], b, used(w, b)).0[i % slots(b)] < n);
            }
        }
    }
}

// Both pack and successful unpack establish represents for their actual data.
// Each output word is fixed by the corresponding slice of the 4096 indices.
proof fn encoded_word(data: Seq<u64>, xs: Seq<u8>, n: usize, w: int)
    requires represents(data, xs, n), 2 <= n, 0 <= w < data.len(),
    ensures ({
        let b = width(n, true);
        let c = used(w, b);
        let fmt = format(n, b, c);
        let values = xs.subrange(w * slots(b), w * slots(b) + c);
        let bytes = U64Le.spec_serialize(data[w]);
        &&& fmt.spec_parse(bytes) == Some((8int, values))
        &&& fmt.spec_serialize(values) == bytes
        &&& U64Le.spec_parse(fmt.spec_serialize(values)) == Some((8int, data[w]))
    }),
{
    let b = width(n, true);
    let c = used(w, b);
    dimensions(n);
    word_bounds(w, b);
    entries(data, w, b);
    let values = xs.subrange(w * slots(b), w * slots(b) + c);
    let fields = split(data[w], b, c).0;
    assert forall|j: int| 0 <= j < c implies #[trigger] fields[j] == values[j] < n by {
        slot_index(w, j, b);
        assert(xs[w * slots(b) + j] == at(data, w * slots(b) + j, b));
    }
    assert(values =~= fields);
    word(data[w], n, b, c);
    U64Le.theorem_serialize_parse_roundtrip(data[w]);
}

proof fn canonical(data: Seq<u64>, xs: Seq<u8>, repacked: Seq<u64>, n: usize)
    requires represents(data, xs, n), represents(repacked, xs, n),
    ensures data == repacked, accepts(data, n),
{
    acceptance(data, n);
    assert forall|w: int| 0 <= w < data.len() implies #[trigger] data[w] == repacked[w] by {
        encoded_word(data, xs, n, w);
        encoded_word(repacked, xs, n, w);
    }
    assert(data =~= repacked);
}

}
