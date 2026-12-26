//! Non-straddling, least-significant-slot-first words for a 16³ section.
#[cfg(verus_keep_ghost)]
use vstd::prelude::*;

#[cfg(verus_keep_ghost)]
#[path = "palette/proof.rs"]
pub mod proof;
#[cfg(verus_keep_ghost)]
use proof::*;

#[cfg_attr(verus_keep_ghost, verus_verify)]
pub const CELLS: usize = 4096;

/// Borrowed cell data shared by the simulation and format adapters. A packed
/// palette follows the resident order and can have unused entries after edits.
#[cfg_attr(verus_keep_ghost, verus_verify)]
#[cfg_attr(not(verus_keep_ghost), derive(Clone, Copy, Debug, PartialEq))]
pub enum SectionView<'a> {
    Raw(&'a [u8]),
    Uniform(u8),
    Packed {
        palette: &'a [u8],
        words: &'a [u64],
        bits: usize,
    },
}

#[cfg(verus_keep_ghost)]
verus! {
impl SectionView<'_> {
    pub open spec fn valid(&self) -> bool {
        match self {
            Self::Raw(raw) => raw@.len() == CELLS,
            Self::Uniform(_) => true,
            Self::Packed { palette, words, bits } => {
                &&& 2 <= palette@.len() <= 256
                &&& 1 <= *bits <= 8
                &&& words@.len() == size(*bits)
                &&& forall|j: int| 0 <= j < CELLS ==> #[trigger] at(words@, j, *bits) < palette@.len()
            },
        }
    }

    pub open spec fn cells(&self) -> Seq<u8> {
        match self {
            Self::Raw(raw) => raw@,
            Self::Uniform(block) => Seq::new(CELLS as nat, |_: int| *block),
            Self::Packed { palette, words, bits } =>
                Seq::new(CELLS as nat, |j: int| palette@[at(words@, j, *bits) as int]),
        }
    }
}
}

/// Minimum nonzero width of indices into a palette of 1 to 256 entries.
/* Explicit intervals expose both the minimum width and its upper bound.
 * Origin Rust: (usize::BITS - (palette_len - 1).leading_zeros()).max(4) as usize
 */
#[cfg_attr(verus_keep_ghost, verus_spec(r =>
    requires 1 <= n <= 256,
    ensures r == width(n), fits(r, n),
        r > 1 ==> n > (1u64 << ((r - 1) as usize)),
))]
pub fn bits(n: usize) -> usize {
    #[cfg(verus_keep_ghost)]
    proof! {
        assert(1u64 << 1 == 2 && 1u64 << 2 == 4 && 1u64 << 3 == 8 && 1u64 << 4 == 16
            && 1u64 << 5 == 32 && 1u64 << 6 == 64 && 1u64 << 7 == 128 && 1u64 << 8 == 256)
            by(bit_vector);
    }
    if n <= 2 {
        1
    } else if n <= 4 {
        2
    } else if n <= 8 {
        3
    } else if n <= 16 {
        4
    } else if n <= 32 {
        5
    } else if n <= 64 {
        6
    } else if n <= 128 {
        7
    } else {
        8
    }
}

/* Accumulate a word in a register. prefix describes its populated slots and zero tail.
 * Origin Rust: <none; new executable code>
 */
#[cfg_attr(verus_keep_ghost, verus_spec(r =>
    requires fits(b, _n), bounded(xs@, _n), 0 <= w < size(b),
    ensures prefix(r, xs@, w * slots(b), used(w as int, b), b),
))]
#[inline]
fn pack_word(xs: &[u8], _n: usize, b: usize, w: usize) -> u64 {
    #[cfg(verus_keep_ghost)]
    proof! { layout(b); word_bounds(w as int, b); }
    let p = 64 / b;
    let start = w * p;
    let count = p.min(CELLS - start);
    #[cfg(verus_keep_ghost)]
    proof! { assert(0u64 >> 0usize == 0) by(bit_vector); }
    let mut word = 0u64;
    let mut j = 0;
    #[cfg_attr(verus_keep_ghost, verus_spec(
        invariant
            fits(b, _n), bounded(xs@, _n),
            j <= count <= slots(b), start + count <= CELLS,
            prefix(word, xs@, start as int, j as int, b),
        decreases count - j,
    ))]
    while j < count {
        #[cfg(verus_keep_ghost)]
        proof! {
            span(j as int, b);
            append(word, xs@, start as int, j as int, b);
        }
        word |= (xs[start + j] as u64) << (j * b);
        j += 1;
    }
    word
}

/* Share the non-straddling layout across disk and memory. Release builds need no
 * extra palette-length argument in the loop, so n is used only by the contract.
 * Origin Rust: let mut data = vec![0; indices.len().div_ceil(per_word)];
 * for (i, &index) in indices.iter().enumerate() {
 *     data[i / per_word] |= u64::from(index) << ((i % per_word) * bits);
 * }
 * data
 */
#[cfg_attr(verus_keep_ghost, verus_spec(r =>
    requires fits(b, n), bounded(xs@, n),
    ensures r@.len() == size(b), padded(r@, b),
        forall|i: int| 0 <= i < CELLS ==> #[trigger] at(r@, i, b) == xs@[i],
))]
pub fn pack_words(xs: &[u8], n: usize, b: usize) -> Vec<u64> {
    #[cfg(verus_keep_ghost)]
    proof! { layout(b); }
    let len = 1 + (CELLS - 1) / (64 / b);
    let mut words = Vec::with_capacity(len);
    #[cfg_attr(verus_keep_ghost, verus_spec(
        invariant
            bounded(xs@, n), fits(b, n), words@.len() <= len == size(b),
            forall|w: int| 0 <= w < words@.len() ==>
                prefix(#[trigger] words@[w], xs@, w * slots(b), used(w, b), b),
        decreases len - words@.len(),
    ))]
    while words.len() < len {
        words.push(pack_word(xs, n, b, words.len()));
    }
    #[cfg(verus_keep_ghost)]
    proof! {
        assert forall|i: int| 0 <= i < CELLS implies #[trigger] at(words@, i, b) == xs@[i] by {
            locate(i, b);
            let w = i / slots(b);
            assert(prefix(words@[w], xs@, w * slots(b), used(w, b), b));
            assert(xs@[w * slots(b) + i % slots(b)] == xs@[i]);
        }
    }
    words
}

/* One field operation for random reads and checked archive decoding.
 * Origin Rust: let value = (word >> (slot * bits)) & mask;
 */
#[cfg_attr(verus_keep_ghost, verus_spec(
    requires 1 <= b <= 8, j < slots(b),
    returns field(word, j * b, b),
))]
#[inline]
pub fn extract(word: u64, j: usize, b: usize) -> u64 {
    #[cfg(verus_keep_ghost)]
    proof! { layout(b); span(j as int, b); }
    (word >> (j * b)) & ((1u64 << b) - 1)
}
