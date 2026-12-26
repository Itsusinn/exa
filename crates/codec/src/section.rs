//! Canonical v3 numeric section layout. Stable names and rkyv belong to the server.
#[cfg(verus_keep_ghost)]
use vstd::prelude::*;

#[cfg(verus_keep_ghost)]
use exa_model::palette::proof::*;

use exa_model::palette::{bits, extract, pack_words, SectionView, CELLS};

#[cfg(test)]
#[path = "section/tests.rs"]
mod tests;

/* Keep the failing word available to the anyhow adapter without formatting in the kernel.
 * Origin Rust: <none; new executable code>
 */
#[derive(Debug, PartialEq)]
#[cfg_attr(verus_keep_ghost, verus_verify)]
pub enum Invalid {
    Palette,
    Single,
    Length,
    Padding(usize),
    Index,
}

#[cfg(verus_keep_ghost)]
verus! {

pub open spec fn disk_width(n: usize) -> usize {
    if n <= 16 { 4 } else { width(n) }
}

pub open spec fn valid(data: Seq<u64>, n: usize) -> bool {
    let b = disk_width(n);
    &&& 1 <= n <= 256
    &&& if n == 1 { data.len() == 0 } else {
        &&& data.len() == size(b)
        &&& padded(data, b)
        &&& forall|i: int| 0 <= i < CELLS ==> #[trigger] at(data, i, b) < n
    }
}

pub open spec fn represents(data: Seq<u64>, xs: Seq<u8>, n: usize) -> bool {
    &&& valid(data, n)
    &&& bounded(xs, n)
    &&& forall|i: int| 0 <= i < CELLS ==> #[trigger] xs[i] ==
        (if n == 1 { 0int } else { at(data, i, disk_width(n)) as int })
}

pub proof fn round_trip(data: Seq<u64>, xs: Seq<u8>, ys: Seq<u8>, n: usize)
    requires represents(data, xs, n), represents(data, ys, n),
    ensures xs == ys,
{
    assert(xs =~= ys);
}

}

/// The v3 archive uses at least four bits in every nonuniform section.
#[cfg_attr(verus_keep_ghost, verus_spec(r =>
    requires 1 <= n <= 256,
    ensures r == disk_width(n), fits(r, n), r >= 4,
        r > 4 ==> n > (1u64 << (r - 1)),
))]
fn disk_bits(n: usize) -> usize {
    #[cfg(verus_keep_ghost)]
    proof! { assert(1u64 << 4 == 16) by(bit_vector); }
    bits(n).max(4)
}

/* Keep the single-colour sentinel outside the shared word encoder.
 * Origin Rust: if palette_len == 1 { return vec![]; }
 * let bits = bits(palette_len);
 * let per_word = 64 / bits;
 */
#[cfg_attr(verus_keep_ghost, verus_spec(r =>
    requires 1 <= n <= 256, bounded(indices@, n),
    ensures represents(r@, indices@, n),
))]
pub(crate) fn pack(indices: &[u8], n: usize) -> Vec<u64> {
    if n == 1 {
        return Vec::new();
    }
    pack_words(indices, n, disk_bits(n))
}

/* Validate a whole word before advancing the decoded prefix.
 * Origin Rust: anyhow::ensure!((1..=256).contains(&palette_len), "invalid palette length");
 * if palette_len == 1 {
 *     anyhow::ensure!(data.is_empty(), "single-state section must omit packed data");
 *     return Ok(vec![0; BLOCKS]);
 * }
 * let bits = bits(palette_len);
 * let per_word = 64 / bits;
 * anyhow::ensure!(data.len() == BLOCKS.div_ceil(per_word), "invalid packed block data length");
 * let mask = (1u64 << bits) - 1;
 * let mut indices = Vec::with_capacity(BLOCKS);
 * for (word_index, &word) in data.iter().enumerate() {
 *     let used = per_word.min(BLOCKS - indices.len());
 *     let used_bits = used * bits;
 *     anyhow::ensure!(used_bits == 64 || word >> used_bits == 0,
 *         "nonzero packed padding at word {word_index}");
 *     for slot in 0..used {
 *         let value = (word >> (slot * bits)) & mask;
 *         anyhow::ensure!(value < palette_len as u64, "palette index out of bounds");
 *         indices.push(value as u8);
 *     }
 * }
 * Ok(indices)
 */
#[cfg_attr(verus_keep_ghost, verus_spec(r =>
    ensures
        r.is_ok() == valid(data@, n),
        r matches Ok(xs) ==> represents(data@, xs@, n),
        forall|source: Seq<u8>| #[trigger] represents(data@, source, n) ==>
            match r { Ok(xs) => xs@ == source, Err(_) => false },
))]
pub(crate) fn unpack(data: &[u64], n: usize) -> Result<Vec<u8>, Invalid> {
    if n == 0 || n > 256 {
        return Err(Invalid::Palette);
    }
    if n == 1 {
        if !data.is_empty() {
            return Err(Invalid::Single);
        }
        let zeros = vec![0; CELLS];
        #[cfg(verus_keep_ghost)]
        proof! {
            assert forall|src: Seq<u8>| #[trigger] represents(data@, src, n) implies zeros@ == src by {
                round_trip(data@, zeros@, src, n);
            }
        }
        return Ok(zeros);
    }
    let b = disk_bits(n);
    #[cfg(verus_keep_ghost)]
    proof! { layout(b); }
    let p = 64 / b;
    if data.len() != 1 + (CELLS - 1) / p {
        return Err(Invalid::Length);
    }
    let mut xs = Vec::with_capacity(CELLS);
    let mut w = 0;
    #[cfg_attr(verus_keep_ghost, verus_spec(
        invariant
            2 <= n <= 256, b == disk_width(n), fits(b, n), p == slots(b),
            w <= data@.len() == size(b),
            xs@.len() == (if w < data@.len() { w * p } else { CELLS as int }),
            forall|k: int| 0 <= k < w ==> clear(#[trigger] data@[k], used(k, b) * b),
            forall|i: int| 0 <= i < xs@.len() ==> #[trigger] xs@[i] == at(data@, i, b) < n,
        decreases data@.len() - w,
    ))]
    while w < data.len() {
        #[cfg(verus_keep_ghost)]
        proof! { word_bounds(w as int, b); }
        let word = data[w];
        let count = p.min(CELLS - xs.len());
        let end = count * b;
        if end != 64 && word >> end != 0 {
            #[cfg(verus_keep_ghost)]
            proof! { assert(!clear(data@[w as int], used(w as int, b) * b)); }
            return Err(Invalid::Padding(w));
        }
        let mut j = 0;
        #[cfg_attr(verus_keep_ghost, verus_spec(
            invariant
                2 <= n <= 256, b == disk_width(n), fits(b, n), p == slots(b),
                w < data@.len() == size(b), word == data@[w as int],
                j <= count == used(w as int, b), count <= p,
                xs@.len() == w * p + j,
                forall|i: int| 0 <= i < xs@.len() ==> #[trigger] xs@[i] == at(data@, i, b) < n,
            decreases count - j,
        ))]
        while j < count {
            let value = extract(word, j, b);
            #[cfg(verus_keep_ghost)]
            proof! {
                slot_index(w as int, j as int, b);
                assert(value == at(data@, xs@.len() as int, b));
            }
            if value >= n as u64 {
                return Err(Invalid::Index);
            }
            xs.push(value as u8);
            j += 1;
        }
        #[cfg(verus_keep_ghost)]
        proof! {
            layout(b);
            assert((w + 1) * p == w * p + p) by(nonlinear_arith);
            if w + 1 < size(b) { word_bounds(w + 1, b); }
        }
        w += 1;
    }
    #[cfg(verus_keep_ghost)]
    proof! {
        assert forall|i: int| 0 <= i < CELLS implies #[trigger] at(data@, i, b) < n by {
            assert(xs@[i] == at(data@, i, b));
        }
        assert forall|src: Seq<u8>| #[trigger] represents(data@, src, n) implies xs@ == src by {
            round_trip(data@, xs@, src, n);
        }
    }
    Ok(xs)
}

#[cfg(verus_keep_ghost)]
verus! {

pub open spec fn encodes(blocks: Seq<u8>, palette: Seq<u8>, data: Seq<u64>) -> bool {
    let n = palette.len() as usize;
    &&& 1 <= palette.len() <= 256
    &&& valid(data, n)
    &&& blocks.len() == CELLS
    &&& forall|i: int| 0 <= i < CELLS ==> #[trigger] blocks[i] ==
        palette[if n == 1 { 0int } else { at(data, i, disk_width(n)) as int }]
}

pub open spec fn mapped(palette: Seq<u8>, ids: Seq<u8>, k: int) -> bool {
    &&& ids[k] < palette.len()
    &&& palette[ids[k] as int] == k
}

}

/// Encode the logical cells from any resident layout in sorted, minimal palette order.
#[cfg_attr(verus_keep_ghost, verus_spec(r =>
    requires section.valid(), 1 <= limit <= 256,
    ensures
        r.is_some() == bounded(section.cells(), limit),
        r matches Some((palette, data)) ==> {
            &&& encodes(section.cells(), palette@, data@)
            &&& forall|j: int| 0 <= j < palette@.len() ==>
                #[trigger] palette@[j] < limit && section.cells().contains(palette@[j])
            &&& forall|x: int, y: int| 0 <= x < y < palette@.len() ==> palette@[x] < palette@[y]
        },
))]
pub fn capture(section: SectionView<'_>, limit: usize) -> Option<(Vec<u8>, Vec<u64>)> {
    match section {
        SectionView::Uniform(block) => {
            #[cfg(verus_keep_ghost)]
            proof! { assert(section.cells()[0] == block); }
            if block as usize >= limit || limit > 256 {
                return None;
            }
            Some((vec![block], Vec::new()))
        }
        SectionView::Raw(bytes) => capture_raw(bytes, limit),
        SectionView::Packed {
            palette,
            words,
            bits,
        } => capture_packed(palette, words, bits, limit),
    }
}

// Both resident representations use the same canonical order, including when
// an edit has left unused entries in the in-memory palette.
#[cfg_attr(verus_keep_ghost, verus_spec(r =>
    requires limit <= 256,
    ensures
        r.0@.len() <= limit,
        forall|j: int| 0 <= j < limit && #[trigger] seen@[j] ==> mapped(r.0@, r.1@, j),
        forall|j: int| 0 <= j < r.0@.len() ==>
            #[trigger] r.0@[j] < limit && seen@[r.0@[j] as int],
        forall|x: int, y: int| 0 <= x < y < r.0@.len() ==> r.0@[x] < r.0@[y],
))]
fn ordered_ids(seen: &[bool; 256], limit: usize) -> (Vec<u8>, [u8; 256]) {
    let mut ids = [0u8; 256];
    let mut palette = Vec::new();
    let mut k = 0;
    #[cfg_attr(verus_keep_ghost, verus_spec(
        invariant
            palette@.len() <= k <= limit <= 256,
            forall|j: int| 0 <= j < k && #[trigger] seen@[j] ==> mapped(palette@, ids@, j),
            forall|j: int| 0 <= j < palette@.len() ==>
                #[trigger] palette@[j] < k && seen@[palette@[j] as int],
            forall|x: int, y: int| 0 <= x < y < palette@.len() ==> palette@[x] < palette@[y],
        decreases limit - k,
    ))]
    while k < limit {
        if seen[k] {
            ids[k] = palette.len() as u8;
            palette.push(k as u8);
        }
        k += 1;
    }
    (palette, ids)
}

/* Mark then scan the bounded ID space in increasing order. This replaces an
 * unspecced sort/dedup and binary searches with the same ordered palette.
 * Origin Rust: anyhow::ensure!(
 *     blocks.len() == BLOCKS && blocks.iter().all(|b| (*b as usize) < IDS.len()),
 *     "invalid runtime section"
 * );
 * let mut palette_ids = blocks.to_vec();
 * palette_ids.sort_unstable();
 * palette_ids.dedup();
 * let indices: Vec<_> = blocks.iter()
 *     .map(|b| palette_ids.binary_search(b).unwrap() as u8).collect();
 */
#[cfg_attr(verus_keep_ghost, verus_spec(r =>
    requires 1 <= limit <= 256,
    ensures
        r.is_some() == bounded(blocks@, limit),
        r matches Some((palette, data)) ==> {
            &&& encodes(blocks@, palette@, data@)
            &&& forall|i: int| 0 <= i < palette@.len() ==> {
                &&& #[trigger] palette@[i] < limit
                &&& blocks@.contains(palette@[i])
            }
            &&& forall|i: int, j: int| 0 <= i < j < palette@.len() ==>
                palette@[i] < palette@[j]
        },
))]
fn capture_raw(blocks: &[u8], limit: usize) -> Option<(Vec<u8>, Vec<u64>)> {
    if blocks.len() != CELLS || limit > 256 {
        return None;
    }
    let mut seen = [false; 256];
    let mut i = 0;
    #[cfg_attr(verus_keep_ghost, verus_spec(
        invariant
            i <= CELLS == blocks@.len(), limit <= 256,
            forall|j: int| 0 <= j < i ==> #[trigger] blocks@[j] < limit && seen@[blocks@[j] as int],
            forall|k: int| 0 <= k < 256 && #[trigger] seen@[k] ==> blocks@.contains(k as u8),
        decreases CELLS - i,
    ))]
    while i < CELLS {
        let k = blocks[i] as usize;
        if k >= limit {
            return None;
        }
        #[cfg(verus_keep_ghost)]
        proof! { assert(blocks@.contains(k as u8)); }
        seen[k] = true;
        i += 1;
    }
    let (palette, ids) = ordered_ids(&seen, limit);
    #[cfg(verus_keep_ghost)]
    proof! {
        assert(seen@[blocks@[0] as int]);
        assert forall|j: int| 0 <= j < CELLS implies
            mapped(palette@, ids@, #[trigger] blocks@[j] as int) by {
            assert(seen@[blocks@[j] as int]);
        }
    }
    let mut indices = [0u8; CELLS];
    i = 0;
    #[cfg_attr(verus_keep_ghost, verus_spec(
        invariant
            i <= CELLS == blocks@.len(),
            forall|j: int| 0 <= j < CELLS ==> mapped(palette@, ids@, #[trigger] blocks@[j] as int),
            forall|j: int| 0 <= j < i ==> #[trigger] indices@[j] < palette@.len()
                && palette@[indices@[j] as int] == blocks@[j],
        decreases CELLS - i,
    ))]
    while i < CELLS {
        indices[i] = ids[blocks[i] as usize];
        i += 1;
    }
    let data = pack(&indices, palette.len());
    #[cfg(verus_keep_ghost)]
    proof! {
        assert forall|j: int| 0 <= j < CELLS implies #[trigger] blocks@[j] ==
            palette@[if palette@.len() == 1 { 0int }
                else { at(data@, j, disk_width(palette@.len() as usize)) as int }] by {
            assert(palette@[indices@[j] as int] == blocks@[j]);
        }
    }
    Some((palette, data))
}

#[cfg(verus_keep_ghost)]
verus! {
pub open spec fn resident_values(src: Seq<u8>, words: Seq<u64>, b: usize) -> Seq<u8> {
    Seq::new(CELLS as nat, |i: int| src[at(words, i, b) as int])
}

spec fn collected(
    src: Seq<u8>, cells: Seq<u8>, indices: Seq<u8>, seen: Seq<bool>, end: int, limit: usize,
) -> bool {
    &&& forall|j: int| 0 <= j < end ==> #[trigger] indices[j] < src.len()
        && src[indices[j] as int] == cells[j] < limit && seen[cells[j] as int]
    &&& forall|k: int| 0 <= k < 256 && #[trigger] seen[k] ==> cells.contains(k as u8)
}
}

/// Transcode a resident palette without materializing a vector of block IDs.
/// Scratch holds only indices. An edit may remove the last use of a tag, so
/// the output width and even the single-value sentinel depend on actual use.
#[cfg_attr(verus_keep_ghost, verus_spec(r =>
    requires
        1 <= limit <= 256, 1 <= b <= 8, 2 <= src@.len() <= 256,
        words@.len() == size(b),
        forall|j: int| 0 <= j < CELLS ==> #[trigger] at(words@, j, b) < src@.len(),
    ensures
        r.is_some() == bounded(resident_values(src@, words@, b), limit),
        r matches Some((palette, data)) ==> {
            &&& encodes(resident_values(src@, words@, b), palette@, data@)
            &&& forall|j: int| 0 <= j < palette@.len() ==>
                #[trigger] palette@[j] < limit && resident_values(src@, words@, b).contains(palette@[j])
            &&& forall|x: int, y: int| 0 <= x < y < palette@.len() ==> palette@[x] < palette@[y]
        },
))]
fn capture_packed(
    src: &[u8],
    words: &[u64],
    b: usize,
    limit: usize,
) -> Option<(Vec<u8>, Vec<u64>)> {
    if b == 0 || b > 8 || limit > 256 || src.len() > 256 {
        return None;
    }
    #[cfg(verus_keep_ghost)]
    proof! { layout(b); }
    let p = 64 / b;
    if words.len() != 1 + (CELLS - 1) / p {
        return None;
    }
    #[cfg(verus_keep_ghost)]
    proof_decl! { let ghost cells = resident_values(src@, words@, b); }
    let mut seen = [false; 256];
    let mut indices = [0u8; CELLS];
    // Walk complete words so each slot uses a shift, not a division.
    let mut i = 0;
    let mut w = 0;
    #[cfg_attr(verus_keep_ghost, verus_spec(
        invariant
            limit <= 256, src@.len() <= 256, 1 <= b <= 8, p == slots(b),
            w <= words@.len() == size(b),
            i == (if w < size(b) { w * p } else { CELLS as int }),
            cells == resident_values(src@, words@, b),
            forall|j: int| 0 <= j < CELLS ==> #[trigger] at(words@, j, b) < src@.len(),
            collected(src@, cells, indices@, seen@, i as int, limit),
        decreases words@.len() - w,
    ))]
    while w < words.len() {
        #[cfg(verus_keep_ghost)]
        proof! { word_bounds(w as int, b); }
        let word = words[w];
        let count = p.min(CELLS - i);
        let mut j = 0;
        #[cfg_attr(verus_keep_ghost, verus_spec(
            invariant
                limit <= 256, src@.len() <= 256, 1 <= b <= 8, p == slots(b),
                w < words@.len() == size(b), word == words@[w as int],
                j <= count == used(w as int, b), count <= p, i == w * p + j,
                cells == resident_values(src@, words@, b),
                forall|k: int| 0 <= k < CELLS ==> #[trigger] at(words@, k, b) < src@.len(),
                collected(src@, cells, indices@, seen@, i as int, limit),
            decreases count - j,
        ))]
        while j < count {
            let tag = extract(word, j, b);
            #[cfg(verus_keep_ghost)]
            proof! {
                slot_index(w as int, j as int, b);
                assert(tag == at(words@, i as int, b));
                assert(cells[i as int] == src@[tag as int]);
            }
            let tag = tag as usize;
            if tag >= src.len() || src[tag] as usize >= limit {
                return None;
            }
            #[cfg(verus_keep_ghost)]
            proof! { assert(cells.contains(src@[tag as int])); }
            indices[i] = tag as u8;
            seen[src[tag] as usize] = true;
            i += 1;
            j += 1;
        }
        #[cfg(verus_keep_ghost)]
        proof! {
            layout(b);
            assert((w + 1) * p == w * p + p) by(nonlinear_arith);
            if w + 1 < size(b) { word_bounds(w + 1, b); }
        }
        w += 1;
    }
    let (palette, ids) = ordered_ids(&seen, limit);
    #[cfg(verus_keep_ghost)]
    proof! {
        assert forall|j: int| 0 <= j < CELLS implies
            mapped(palette@, ids@, #[trigger] cells[j] as int) by {
            assert(indices@[j] < src@.len());
            assert(seen@[cells[j] as int]);
        }
        assert(mapped(palette@, ids@, cells[0] as int));
    }
    i = 0;
    #[cfg_attr(verus_keep_ghost, verus_spec(
        invariant
            i <= CELLS == cells.len(),
            forall|j: int| 0 <= j < CELLS ==> mapped(palette@, ids@, #[trigger] cells[j] as int),
            forall|j: int| 0 <= j < i ==> #[trigger] indices@[j] < palette@.len()
                && palette@[indices@[j] as int] == cells[j],
            forall|j: int| i <= j < CELLS ==> #[trigger] indices@[j] < src@.len()
                && src@[indices@[j] as int] == cells[j],
        decreases CELLS - i,
    ))]
    while i < CELLS {
        indices[i] = ids[src[indices[i] as usize] as usize];
        i += 1;
    }
    let data = pack(&indices, palette.len());
    #[cfg(verus_keep_ghost)]
    proof! {
        assert forall|j: int| 0 <= j < CELLS implies #[trigger] cells[j] ==
            palette@[if palette@.len() == 1 { 0int }
                else { at(data@, j, disk_width(palette@.len() as usize)) as int }] by {
            assert(palette@[indices@[j] as int] == cells[j]);
        }
    }
    Some((palette, data))
}

/* Resolve tags in place, preserving the original palette order on read.
 * Origin Rust: Ok(unpack(&self.data, palette.len())?.iter()
 *     .map(|&i| palette[i as usize]).collect())
 */
#[cfg_attr(verus_keep_ghost, verus_spec(r =>
    ensures
        r.is_ok() == valid(data@, palette@.len() as usize),
        r matches Ok(xs) ==> encodes(xs@, palette@, data@),
        forall|source: Seq<u8>| #[trigger] encodes(source, palette@, data@) ==>
            match r { Ok(xs) => xs@ == source, Err(_) => false },
))]
pub fn restore(data: &[u64], palette: &[u8]) -> Result<Vec<u8>, Invalid> {
    let mut xs = unpack(data, palette.len())?;
    #[cfg(verus_keep_ghost)]
    proof_decl! { let ghost tags = xs@; }
    let mut i = 0;
    #[cfg_attr(verus_keep_ghost, verus_spec(
        invariant
            i <= xs@.len() == CELLS, 1 <= palette@.len() <= 256,
            represents(data@, tags, palette@.len() as usize),
            forall|j: int| 0 <= j < CELLS ==> #[trigger] xs@[j] ==
                (if j < i { palette@[tags[j] as int] } else { tags[j] }),
        decreases CELLS - i,
    ))]
    while i < CELLS {
        let tag = xs[i] as usize;
        xs[i] = palette[tag];
        i += 1;
    }
    #[cfg(verus_keep_ghost)]
    proof! {
        assert forall|src: Seq<u8>| #[trigger] encodes(src, palette@, data@) implies xs@ == src by {
            assert(xs@ =~= src);
        }
    }
    Ok(xs)
}

#[cfg(not(verus_keep_ghost))]
impl std::fmt::Display for Invalid {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        match self {
            Self::Palette => f.write_str("invalid palette length"),
            Self::Single => f.write_str("single-state section must omit packed data"),
            Self::Length => f.write_str("invalid packed block data length"),
            Self::Padding(w) => write!(f, "nonzero packed padding at word {w}"),
            Self::Index => f.write_str("palette index out of bounds"),
        }
    }
}

#[cfg(not(verus_keep_ghost))]
impl std::error::Error for Invalid {}
