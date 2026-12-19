use vstd::set_lib::{lemma_len_subset, range_set_properties};

verus! {

// first[t] points at the first use of tag t in the processed prefix.
spec fn ordered(first: Seq<int>, palette: Seq<u8>, tags: Seq<u8>, end: int) -> bool {
    &&& first.len() == palette.len()
    &&& forall|t: int| 0 <= t < first.len() ==>
        0 <= #[trigger] first[t] < end && tags[first[t]] == t
    &&& forall|j: int, k: int| 0 <= j < k < first.len() ==> first[j] < first[k]
    &&& forall|i: int| 0 <= i < end ==> first[#[trigger] tags[i] as int] <= i
}

impl Section {
    pub closed spec fn first_seen_order(&self) -> bool {
        match self.0 {
            Storage::Packed { palette, words, bits, .. } => {
                let tags = Seq::new(CELLS as nat, |k: int| at(words@, k, bits as usize) as u8);
                &&& palette@.no_duplicates()
                &&& exists|first: Seq<int>| ordered(first, palette@, tags, CELLS as int)
            },
            _ => true,
        }
    }

    pub closed spec fn valid(&self) -> bool {
        match self.0 {
            Storage::Raw(xs) => xs@.len() == CELLS,
            Storage::Uniform(_) => true,
            Storage::Packed { palette, words, bits, per_word } => {
                let b = bits as usize;
                &&& 2 <= palette@.len() <= 256
                &&& 1 <= b <= 8
                &&& b == width(palette@.len() as usize, false)
                &&& per_word == slots(b)
                &&& words@.len() == size(b)
                &&& padded(words@, b)
                &&& forall|i: int| 0 <= i < CELLS ==> #[trigger] at(words@, i, b) < palette@.len()
            },
        }
    }

    pub closed spec fn raw_storage(&self) -> bool {
        self.0 is Raw
    }

    pub closed spec fn cells(&self) -> Seq<u8> {
        match self.0 {
            Storage::Raw(xs) => xs@,
            Storage::Uniform(x) => Seq::new(CELLS as nat, |i: int| x),
            Storage::Packed { palette, words, bits, .. } =>
                Seq::new(CELLS as nat, |i: int| palette@[at(words@, i, bits as usize) as int]),
        }
    }
}

// An inverse table makes the palette injective. All byte values, including 255,
// can be present, so a palette length must not itself be stored in a byte.
proof fn palette_bound(p: Seq<u8>, ids: Seq<usize>)
    requires forall|j: int| 0 <= j < p.len() ==> ids[#[trigger] p[j] as int] == j,
    ensures p.len() <= 256,
{
    assert(p.no_duplicates());
    p.unique_seq_to_set();
    range_set_properties(0u8, 255u8);
    let bytes = Set::<u8>::range_inclusive(0, 255);
    assert(bytes.len() == 256);
    assert(p.to_set().subset_of(bytes));
    lemma_len_subset(p.to_set(), bytes);
}

}
