//! A resident 16³ section with a single logical cell order across storage formats.
#[cfg(verus_keep_ghost)]
use vstd::prelude::*;

#[cfg(verus_keep_ghost)]
use exa_model::palette::proof::*;
#[cfg(verus_keep_ghost)]
include!("section/proof.rs");

use exa_model::palette::{bits, extract, pack_words, SectionView, CELLS};
#[cfg(not(verus_keep_ghost))]
use std::ops::Index;

/// Raw bytes, a single repeated value, or bit-packed palette indices.
#[cfg_attr(verus_keep_ghost, verus_verify)]
#[cfg_attr(not(verus_keep_ghost), derive(Clone, Debug))]
pub struct PalettedSection(Storage);

#[cfg_attr(verus_keep_ghost, verus_verify)]
#[cfg_attr(not(verus_keep_ghost), derive(Clone, Debug, PartialEq))]
/* Keep the discriminant and both layout bytes together before the vectors.
 * Origin Rust: enum Storage { Raw(Vec<u8>), Uniform(u8),
 */
#[repr(u8)]
enum Storage {
    Raw(Vec<u8>),
    Uniform(u8),
    Packed {
        /* vstd has no into_boxed_slice contract. Keep the vectors and narrow
         * the two layout fields to offset the extra capacity counters.
         * Origin Rust: palette: Box<[u8]>, words: Box<[u64]>, bits: usize, per_word: usize,
         */
        bits: u8,
        per_word: u8,
        palette: Vec<u8>,
        words: Vec<u64>,
    },
}

impl PalettedSection {
    #[cfg(not(verus_keep_ghost))]
    pub(super) fn raw(blocks: Vec<u8>) -> Self {
        debug_assert_eq!(blocks.len(), CELLS);
        Self(Storage::Raw(blocks))
    }

    #[cfg_attr(verus_keep_ghost, verus_spec(returns !self.raw_storage()))]
    pub fn is_compact(&self) -> bool {
        !matches!(self.0, Storage::Raw(_))
    }

    /// Share a snapshot's actual representation without allocating or exposing mutation.
    #[cfg_attr(verus_keep_ghost, verus_spec(r =>
        requires self.valid(),
        ensures r.valid(), r.cells() == self.cells(),
    ))]
    pub fn view(&self) -> SectionView<'_> {
        match &self.0 {
            Storage::Raw(bytes) => SectionView::Raw(bytes.as_slice()),
            Storage::Uniform(block) => SectionView::Uniform(*block),
            Storage::Packed {
                palette,
                words,
                bits,
                ..
            } => SectionView::Packed {
                palette: palette.as_slice(),
                words: words.as_slice(),
                bits: *bits as usize,
            },
        }
    }

    /// The caller can keep the original Arc when this returns None.
    #[cfg_attr(verus_keep_ghost, verus_spec(r =>
        requires self.valid(),
        ensures r.is_some() == self.raw_storage(),
            r matches Some(s) ==> {
                &&& s.valid()
                &&& !s.raw_storage()
                &&& s.cells() == self.cells()
                &&& s.first_seen_order()
            },
    ))]
    pub fn compact(&self) -> Option<Self> {
        let Storage::Raw(blocks) = &self.0 else {
            return None;
        };
        /* The prefix invariant witnesses the uniform fast path.
         * Origin Rust: if blocks.iter().all(|&b| b == blocks[0]) {
         *     return Some(Self(Storage::Uniform(blocks[0])));
         * }
         */
        let mut i = 1;
        #[cfg_attr(verus_keep_ghost, verus_spec(
            invariant
                1 <= i <= CELLS == blocks@.len(),
                forall|j: int| 0 <= j < i ==> #[trigger] blocks@[j] == blocks@[0],
            decreases CELLS - i,
        ))]
        while i < blocks.len() && blocks[i] == blocks[0] {
            i += 1;
        }
        if i == CELLS {
            let section = Self(Storage::Uniform(blocks[0]));
            #[cfg(verus_keep_ghost)]
            proof! { assert(section.cells() =~= blocks@); }
            return Some(section);
        }
        let mut ids = [usize::MAX; 256];
        let mut palette = Vec::new();
        /* Record the tags in a temporary stack buffer in the first-occurrence
         * pass, then pack with the same verified kernel as disk sections.
         * Origin Rust: for &block in blocks {
         *     let id = &mut ids[usize::from(block)];
         *     if *id == usize::MAX {
         *         *id = palette.len();
         *         palette.push(block);
         *     }
         * }
         * let bits = usize::BITS as usize - (palette.len() - 1).leading_zeros() as usize;
         * let per_word = 64 / bits;
         * let mut words = vec![0u64; CELLS.div_ceil(per_word)];
         * for (i, &block) in blocks.iter().enumerate() {
         *     words[i / per_word] |= (ids[usize::from(block)] as u64) << (i % per_word * bits);
         * }
         * Some(Self(Storage::Packed {
         *     palette: palette.into_boxed_slice(), words: words.into_boxed_slice(), bits, per_word,
         * }))
         */
        let mut indices = [0u8; CELLS];
        #[cfg(verus_keep_ghost)]
        proof_decl! { let ghost mut first = Seq::<int>::empty(); }
        let mut pos = 0;
        #[cfg_attr(verus_keep_ghost, verus_spec(
            invariant
                pos <= CELLS == blocks@.len(), palette@.len() <= 256,
                ordered(first, palette@, indices@, pos as int),
                forall|j: int| 0 <= j < palette@.len() ==> ids@[#[trigger] palette@[j] as int] == j,
                forall|k: int| 0 <= k < 256 && #[trigger] ids@[k] != usize::MAX ==>
                    ids@[k] < palette@.len() && palette@[ids@[k] as int] == k,
                forall|j: int| 0 <= j < pos ==> #[trigger] indices@[j] < palette@.len()
                    && palette@[indices@[j] as int] == blocks@[j],
            decreases CELLS - pos,
        ))]
        while pos < CELLS {
            let block = blocks[pos];
            let key = block as usize;
            if ids[key] == usize::MAX {
                ids[key] = palette.len();
                palette.push(block);
                #[cfg(verus_keep_ghost)]
                proof! {
                    palette_bound(palette@, ids@);
                    first = first.push(pos as int);
                }
            }
            indices[pos] = ids[key] as u8;
            pos += 1;
        }
        #[cfg(verus_keep_ghost)]
        proof! {
            assert(indices@[0] != indices@[i as int]);
            assert(palette@.len() >= 2);
        }
        let b = bits(palette.len());
        let words = pack_words(&indices, palette.len(), b);
        #[cfg(verus_keep_ghost)]
        proof! {
            layout(b);
            assert forall|j: int| 0 <= j < CELLS implies
                #[trigger] at(words@, j, b) < palette@.len() by {
                assert(indices@[j] < palette@.len());
            }
            assert forall|j: int| 0 <= j < CELLS implies
                palette@[at(words@, j, b) as int] == #[trigger] blocks@[j] by {
                assert(at(words@, j, b) == indices@[j]);
            }
        }
        let section = Self(Storage::Packed {
            palette,
            words,
            bits: b as u8,
            per_word: (64 / b) as u8,
        });
        #[cfg(verus_keep_ghost)]
        proof! {
            assert(section.cells() =~= blocks@);
            assert(palette@.no_duplicates());
            assert(Seq::new(CELLS as nat, |k: int| at(words@, k, b) as u8) =~= indices@);
            assert(section.first_seen_order());
        }
        Some(section)
    }

    #[cfg(not(verus_keep_ghost))]
    pub fn iter(&self) -> impl ExactSizeIterator<Item = &u8> {
        (0..CELLS).map(|i| &self[i])
    }

    #[cfg_attr(verus_keep_ghost, verus_spec(
        requires self.valid(), old(out)@.len() + CELLS <= usize::MAX,
        ensures final(out)@ == old(out)@ + self.cells(),
    ))]
    pub fn append_to(&self, out: &mut Vec<u8>) {
        match &self.0 {
            Storage::Raw(bytes) => out.extend_from_slice(bytes),
            Storage::Uniform(block) => out.resize(out.len() + CELLS, *block),
            /* The iterator adapter has no elementwise contract in vstd.
             * Origin Rust: Storage::Packed { .. } => out.extend(self.iter().copied()),
             */
            Storage::Packed { .. } => {
                out.reserve(CELLS);
                let mut i = 0;
                #[cfg_attr(verus_keep_ghost, verus_spec(
                    invariant
                        self.valid(), i <= CELLS == self.cells().len(),
                        out@ == old(out)@ + self.cells().take(i as int),
                    decreases CELLS - i,
                ))]
                while i < CELLS {
                    out.push(*self.read(i));
                    #[cfg(verus_keep_ghost)]
                    proof! { assert(out@ =~= old(out)@ + self.cells().take(i + 1)); }
                    i += 1;
                }
            }
        }
        #[cfg(verus_keep_ghost)]
        proof! { assert(out@ =~= old(out)@ + self.cells()); }
    }

    #[cfg_attr(verus_keep_ghost, verus_spec(r =>
        requires self.valid(),
        ensures r@ == self.cells(),
    ))]
    pub fn unpack(&self) -> Vec<u8> {
        let mut bytes = Vec::with_capacity(CELLS);
        self.append_to(&mut bytes);
        bytes
    }

    /// Called only on the writer's unique copy after Arc::make_mut.
    #[cfg_attr(verus_keep_ghost, verus_spec(r =>
        requires old(self).valid(),
        ensures r@ == old(self).cells(), r@.len() == CELLS,
            final(r)@.len() == CELLS ==> final(self).valid(),
            final(self).raw_storage(), final(self).cells() == final(r)@,
    ))]
    pub fn make_raw(&mut self) -> &mut [u8] {
        if self.is_compact() {
            self.0 = Storage::Raw(self.unpack());
        }
        /* Option::expect carries the obligation to prove that expansion succeeded.
         * Origin Rust: match &mut self.0 {
         *     Storage::Raw(bytes) => bytes,
         *     _ => unreachable!("section expanded above"),
         * }
         */
        match &mut self.0 {
            Storage::Raw(bytes) => Some(bytes.as_mut_slice()),
            _ => None,
        }
        .expect("section expanded above")
    }

    /// Reuse packed storage when the new block already has a tag.
    #[cfg_attr(verus_keep_ghost, verus_spec(
        requires old(self).valid(), i < CELLS,
        ensures final(self).valid(),
            final(self).raw_storage() == !old(self).has_tag(block),
            final(self).cells() == old(self).cells().update(i as int, block),
    ))]
    pub(super) fn set(&mut self, i: usize, block: u8) {
        if let Storage::Packed {
            palette,
            words,
            bits,
            per_word,
        } = &mut self.0
        {
            if let Some(tag) = find_tag(palette, block) {
                let b = *bits as usize;
                let p = *per_word as usize;
                #[cfg(verus_keep_ghost)]
                proof! { layout(b); locate(i as int, b); }
                let w = i / p;
                let shift = i % p * b;
                let mask = ((1u64 << b) - 1) << shift;
                #[cfg(verus_keep_ghost)]
                proof_decl! { let ghost before = words@; }
                words[w] = (words[w] & !mask) | ((tag as u64) << shift);
                #[cfg(verus_keep_ghost)]
                proof! {
                    edited(before, words@, i as int, tag as u64, b);
                    assert(self.cells() =~= old(self).cells().update(i as int, block));
                }
                return;
            }
        }
        self.make_raw()[i] = block;
    }

    /* Keep the trait adapter thin so the same reader can carry an explicit precondition.
     * Origin Rust: fn index(&self, i: usize) -> &u8 {
     */
    #[inline]
    #[cfg_attr(verus_keep_ghost, verus_spec(r =>
        requires self.valid(), i < CELLS,
        ensures *r == self.cells()[i as int],
    ))]
    fn read(&self, i: usize) -> &u8 {
        match &self.0 {
            Storage::Raw(bytes) => &bytes[i],
            Storage::Uniform(block) => block,
            Storage::Packed {
                palette,
                words,
                bits,
                per_word,
            } => {
                /* Widen small layout fields only for addressing.
                 * Origin Rust: let word = words[i / per_word];
                 * let id = (word >> (i % per_word * bits)) & ((1u64 << bits) - 1);
                 */
                let p = *per_word as usize;
                #[cfg(verus_keep_ghost)]
                proof! { layout(*bits as usize); locate(i as int, *bits as usize); }
                let word = words[i / p];
                let id = extract(word, i % p, *bits as usize);
                #[cfg(verus_keep_ghost)]
                proof! { assert(id == at(words@, i as int, *bits as usize)); }
                &palette[id as usize]
            }
        }
    }
}

#[cfg_attr(verus_keep_ghost, verus_spec(r =>
    ensures r matches Some(t) ==> t < palette@.len() && palette@[t as int] == block,
        r.is_none() ==> !palette@.contains(block),
))]
fn find_tag(palette: &[u8], block: u8) -> Option<usize> {
    let mut i = 0;
    #[cfg_attr(verus_keep_ghost, verus_spec(
        invariant i <= palette@.len(),
            forall|k: int| 0 <= k < i ==> #[trigger] palette@[k] != block,
        decreases palette@.len() - i,
    ))]
    while i < palette.len() {
        if palette[i] == block {
            return Some(i);
        }
        i += 1;
    }
    None
}

#[cfg(not(verus_keep_ghost))]
impl Index<usize> for PalettedSection {
    type Output = u8;

    #[inline]
    fn index(&self, i: usize) -> &u8 {
        assert!(i < CELLS);
        self.read(i)
    }
}

#[cfg(not(verus_keep_ghost))]
impl PartialEq for PalettedSection {
    fn eq(&self, other: &Self) -> bool {
        match (&self.0, &other.0) {
            (Storage::Raw(a), Storage::Raw(b)) => a == b,
            (Storage::Uniform(a), Storage::Uniform(b)) => a == b,
            (Storage::Packed { .. }, Storage::Packed { .. }) if self.0 == other.0 => true,
            _ => self.iter().eq(other.iter()),
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn all_byte_palettes_preserve_first_use_reads_and_single_edits() {
        // Two slice pointers, two usize layout fields and a discriminant in the old layout.
        assert!(std::mem::size_of::<PalettedSection>() <= 7 * std::mem::size_of::<usize>());
        for n in 1usize..=256 {
            let palette: Vec<_> = (0..n).map(|k| (k * 197 + 255) as u8).collect();
            let mut source: Vec<_> = (0..CELLS).map(|i| palette[i % n]).collect();
            let raw = PalettedSection::raw(source.clone());
            let cold = raw.compact().unwrap();
            assert_eq!(raw.view(), SectionView::Raw(&source));
            if n == 1 {
                assert_eq!(cold.view(), SectionView::Uniform(palette[0]));
            }
            assert!(cold.iter().copied().eq(source.iter().copied()));
            let mut appended = vec![99, 98];
            cold.append_to(&mut appended);
            assert_eq!(&appended[..2], &[99, 98]);
            assert_eq!(&appended[2..], source);
            match &cold.0 {
                Storage::Packed {
                    palette: actual,
                    bits,
                    per_word,
                    words,
                } => {
                    assert_eq!(actual, &palette);
                    assert_eq!(*bits, n.next_power_of_two().ilog2() as u8);
                    assert_eq!(*per_word, 64 / bits);
                    assert_eq!(words.len(), CELLS.div_ceil(*per_word as usize));
                    assert_eq!(words.capacity(), words.len());
                    assert!(actual.capacity() <= n.next_power_of_two().max(8));
                }
                Storage::Uniform(255) => assert_eq!(n, 1),
                _ => panic!("unexpected storage for {n} distinct values"),
            }
            let mut edited = cold.clone();
            if let SectionView::Packed { words, bits: b, .. } = edited.view() {
                let data = words.as_ptr();
                let p = 64 / b;
                for i in [0, p - 1, p, CELLS - 1] {
                    source[i] = palette[(i + 1) % n];
                    edited.set(i, source[i]);
                }
                assert!(
                    matches!(edited.view(), SectionView::Packed { words, .. } if words.as_ptr() == data)
                );
                assert_eq!(edited.unpack(), source);
            }
            for i in [CELLS - 1, 0, 63, 64, 2048] {
                source[i] ^= 0x80;
                edited.set(i, source[i]);
                assert_eq!(edited.unpack(), source);
            }
            assert_eq!(cold, raw);
            assert_eq!(edited, PalettedSection::raw(source).compact().unwrap());
        }
    }

    #[test]
    fn all_palette_widths_round_trip_and_thaw_on_edit() {
        use exa_model::block::BLOCK_IDS;
        for count in [1, 2, 3, 4, 5, 8, 9, 16, 17, BLOCK_IDS.len()] {
            let source: Vec<_> = (0..CELLS).map(|i| (i % count) as u8).collect();
            let raw = PalettedSection::raw(source.clone());
            let mut cold = raw.compact().unwrap();
            assert!(cold.compact().is_none());
            assert_eq!(cold, raw);
            assert_eq!(cold.unpack(), source);
            assert_eq!(cold[CELLS - 1], source[CELLS - 1]);
            if let Storage::Packed { words, palette, .. } = &cold.0 {
                assert!(words.len() * 8 + palette.len() < CELLS);
            } else {
                assert_eq!(count, 1);
            }
            cold.make_raw()[0] = 7;
            assert_ne!(cold, raw);
            assert!(!cold.is_compact());
            assert_eq!(cold[0], 7);
        }
    }
}
