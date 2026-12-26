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

impl PalettedSection {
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
                &&& fits(b, palette@.len() as usize)
                &&& b == width(palette@.len() as usize)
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

    pub closed spec fn uniform_storage(&self) -> bool {
        self.0 is Uniform
    }

    pub closed spec fn has_parts(&self, p: Seq<u8>, w: Seq<u64>, b: usize) -> bool {
        self.0 matches Storage::Packed { palette, words, bits, .. }
            && p == palette@ && w == words@ && b == bits
    }

    pub closed spec fn has_tag(&self, block: u8) -> bool {
        self.0 matches Storage::Packed { palette, .. } && palette@.contains(block)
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

spec fn replace(x: u64, off: usize, v: u64, b: usize) -> u64 {
    (x & !((((1u64 << b) - 1) as u64) << off)) | (v << off)
}

proof fn write_slot(x: u64, off: usize, v: u64, b: usize, end: usize)
    requires 1 <= b <= 8, off + b <= end <= 64, v < (1u64 << b), clear(x, end as int),
    ensures field(replace(x, off, v, b), off as int, b) == v,
        clear(replace(x, off, v, b), end as int),
{
    let mask = ((1u64 << b) - 1) as u64;
    assert((((x & !(mask << off)) | (v << off)) >> off) & mask == v)
        by(bit_vector) requires 1 <= b <= 8, off + b <= 64,
            mask == ((1u64 << b) - 1) as u64, v < (1u64 << b);
    if end < 64 {
        assert(((x & !(mask << off)) | (v << off)) >> end == 0)
            by(bit_vector) requires 1 <= b <= 8, off + b <= end < 64,
                x >> end == 0, v < (1u64 << b);
    }
}

proof fn other_slot(x: u64, off: usize, v: u64, b: usize, other: usize)
    requires 1 <= b <= 8, off + b <= 64, other + b <= 64,
        off + b <= other || other + b <= off, v < (1u64 << b),
    ensures field(replace(x, off, v, b), other as int, b) == field(x, other as int, b),
{
    let mask = ((1u64 << b) - 1) as u64;
    assert(((((x & !(mask << off)) | (v << off)) >> other) & mask) == ((x >> other) & mask))
        by(bit_vector) requires 1 <= b <= 8, off + b <= 64, other + b <= 64,
            off + b <= other || other + b <= off, mask == ((1u64 << b) - 1) as u64, v < (1u64 << b);
}

proof fn edited(xs: Seq<u64>, ys: Seq<u64>, i: int, v: u64, b: usize)
    requires 1 <= b <= 8, v < (1u64 << b), 0 <= i < CELLS,
        xs.len() == size(b), padded(xs, b),
        ys == xs.update(i / slots(b),
            replace(xs[i / slots(b)], (i % slots(b) * b) as usize, v, b)),
    ensures padded(ys, b), at(ys, i, b) == v,
        forall|k: int| 0 <= k < CELLS && k != i ==> #[trigger] at(ys, k, b) == at(xs, k, b),
{
    locate(i, b);
    let w = i / slots(b);
    let j = i % slots(b);
    let off = (j * b) as usize;
    word_bounds(w, b);
    assert(j * b + b <= used(w, b) * b) by(nonlinear_arith)
        requires j < used(w, b), b > 0;
    write_slot(xs[w], off, v, b, (used(w, b) * b) as usize);
    assert forall|k: int| 0 <= k < CELLS && k != i implies
        #[trigger] at(ys, k, b) == at(xs, k, b) by {
        locate(k, b);
        if k / slots(b) == w {
            let t = k % slots(b);
            span(t, b);
            assert(t * b + b <= 64 && (t * b + b <= j * b || j * b + b <= t * b))
                by(nonlinear_arith) requires t != j, b > 0, (t + 1) * b <= 64;
            other_slot(xs[w], off, v, b, (t * b) as usize);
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
