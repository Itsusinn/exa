//! Compact, lossless copies of validated sections. The representation is
//! independent of the disk encoding and never borrows mapped storage.
use std::ops::Index;

const CELLS: usize = 4096;

#[derive(Clone, Debug)]
pub struct Section(Storage);

#[derive(Clone, Debug, PartialEq)]
enum Storage {
    Raw(Vec<u8>),
    Uniform(u8),
    Packed {
        palette: Box<[u8]>,
        words: Box<[u64]>,
        bits: usize,
        per_word: usize,
    },
}

impl Section {
    pub(super) fn raw(blocks: Vec<u8>) -> Self {
        debug_assert_eq!(blocks.len(), CELLS);
        Self(Storage::Raw(blocks))
    }

    pub fn is_compact(&self) -> bool {
        !matches!(self.0, Storage::Raw(_))
    }

    /// The caller can keep the original Arc when this returns None.
    pub fn compact(&self) -> Option<Self> {
        let Storage::Raw(blocks) = &self.0 else {
            return None;
        };
        if blocks.iter().all(|&b| b == blocks[0]) {
            return Some(Self(Storage::Uniform(blocks[0])));
        }
        let mut ids = [usize::MAX; 256];
        let mut palette = Vec::new();
        for &block in blocks {
            let id = &mut ids[usize::from(block)];
            if *id == usize::MAX {
                *id = palette.len();
                palette.push(block);
            }
        }
        let bits = usize::BITS as usize - (palette.len() - 1).leading_zeros() as usize;
        let per_word = 64 / bits;
        let mut words = vec![0u64; CELLS.div_ceil(per_word)];
        for (i, &block) in blocks.iter().enumerate() {
            words[i / per_word] |= (ids[usize::from(block)] as u64) << (i % per_word * bits);
        }
        Some(Self(Storage::Packed {
            palette: palette.into_boxed_slice(),
            words: words.into_boxed_slice(),
            bits,
            per_word,
        }))
    }

    pub fn iter(&self) -> impl ExactSizeIterator<Item = &u8> {
        (0..CELLS).map(|i| &self[i])
    }

    pub fn append_to(&self, out: &mut Vec<u8>) {
        match &self.0 {
            Storage::Raw(bytes) => out.extend_from_slice(bytes),
            Storage::Uniform(block) => out.resize(out.len() + CELLS, *block),
            Storage::Packed { .. } => out.extend(self.iter().copied()),
        }
    }

    pub(super) fn unpack(&self) -> Vec<u8> {
        let mut bytes = Vec::with_capacity(CELLS);
        self.append_to(&mut bytes);
        bytes
    }

    /// Called only on the writer's unique copy after Arc::make_mut.
    pub fn make_raw(&mut self) -> &mut [u8] {
        if self.is_compact() {
            self.0 = Storage::Raw(self.unpack());
        }
        match &mut self.0 {
            Storage::Raw(bytes) => bytes,
            _ => unreachable!("section expanded above"),
        }
    }
}

impl Index<usize> for Section {
    type Output = u8;

    fn index(&self, i: usize) -> &u8 {
        assert!(i < CELLS);
        match &self.0 {
            Storage::Raw(bytes) => &bytes[i],
            Storage::Uniform(block) => block,
            Storage::Packed {
                palette,
                words,
                bits,
                per_word,
            } => {
                let word = words[i / per_word];
                let id = (word >> (i % per_word * bits)) & ((1u64 << bits) - 1);
                &palette[id as usize]
            }
        }
    }
}

impl PartialEq for Section {
    fn eq(&self, other: &Self) -> bool {
        if self.is_compact() == other.is_compact() {
            // Palette entries always follow first appearance in voxel order.
            self.0 == other.0
        } else {
            self.iter().eq(other.iter())
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn all_palette_widths_round_trip_and_thaw_on_edit() {
        for count in [1, 2, 3, 4, 5, 8, 9, 16, 17, exa_protocol::BLOCK_IDS.len()] {
            let source: Vec<_> = (0..CELLS).map(|i| (i % count) as u8).collect();
            let raw = Section::raw(source.clone());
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
