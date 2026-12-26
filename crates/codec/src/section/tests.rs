use super::*;
#[path = "tests/repack.rs"]
mod repack;

// Independent oracle. Interpret each word as digits in base 2^width and
// rebuild it by Horner's rule in reverse order, without production helpers.
fn reference(tags: &[u8], n: usize) -> Vec<u64> {
    if n == 1 {
        return Vec::new();
    }
    let width = n.next_power_of_two().ilog2().max(4);
    let radix = 2u64.pow(width);
    tags.chunks(64 / width as usize)
        .map(|word| word.iter().rev().fold(0, |x, &v| x * radix + u64::from(v)))
        .collect()
}

#[test]
fn all_disk_widths_match_reference_and_reject_bad_words() {
    for n in 1usize..=256 {
        let tags: Vec<_> = (0..CELLS).map(|i| ((i * 257 + 13) % n) as u8).collect();
        let words = pack(&tags, n);
        assert_eq!(words, reference(&tags, n));
        assert_eq!(unpack(&words, n).unwrap(), tags);
        let ascending: Vec<_> = (0..n).map(|i| i as u8).collect();
        let descending: Vec<_> = ascending.iter().copied().rev().collect();
        let width = bits(n);
        let reversed: Vec<_> = tags.iter().map(|&tag| descending[tag as usize]).collect();
        let resident = pack_words(&reversed, n, width);
        let source = if n == 1 {
            SectionView::Uniform(0)
        } else {
            SectionView::Packed {
                palette: &descending,
                words: &resident,
                bits: width,
            }
        };
        let (ids, data) = capture(source, n).unwrap();
        assert_eq!(ids, ascending);
        assert_eq!(data, words);
        assert!(capture(source, n - 1).is_none());
        let mut extra = words.clone();
        extra.push(0);
        if n == 1 {
            assert_eq!(unpack(&extra, n), Err(Invalid::Single));
            continue;
        }
        assert_eq!(unpack(&extra, n), Err(Invalid::Length));
        assert_eq!(unpack(&words[1..], n), Err(Invalid::Length));
        let width = n.next_power_of_two().ilog2().max(4) as usize;
        let slots = 64 / width;
        for w in [0, words.len() / 2, words.len() - 1] {
            let count = slots.min(CELLS - w * slots);
            for bit in count * width..64 {
                let mut bad = words.clone();
                bad[w] |= 1 << bit;
                assert_eq!(unpack(&bad, n), Err(Invalid::Padding(w)));
            }
            if n < 1 << width {
                let mut bad = words.clone();
                bad[w] |= ((1 << width) - 1) << ((count - 1) * width);
                assert_eq!(unpack(&bad, n), Err(Invalid::Index));
            }
        }
    }
    for n in [0, 257, usize::MAX] {
        assert_eq!(unpack(&[], n), Err(Invalid::Palette));
    }
}

#[test]
fn canonical_words_round_trip_even_with_unused_palette_entries() {
    for n in 1usize..=256 {
        // Include the largest index, leave intermediate entries unused and
        // vary the final slot independently of the regular word boundaries.
        let mut tags = [0; CELLS];
        for (i, x) in tags.iter_mut().enumerate() {
            if (i * 73 + 7) % 29 < 11 || i == CELLS - 1 {
                *x = (n - 1) as u8;
            }
        }
        let words = reference(&tags, n);
        assert_eq!(repack::repack(&words, n).unwrap(), words);
    }
}

#[test]
fn malformed_words_preserve_diagnostic_priority() {
    for n in [17usize, 24, 33, 65] {
        let mut words = reference(&[0; CELLS], n);
        let mid = words.len() / 2;
        // Earlier bad index wins over later bad padding. Within the same
        // word padding wins, and the first failing word number is retained.
        *words.last_mut().unwrap() = u64::MAX;
        words[mid] = n as u64;
        assert_eq!(repack::repack(&words, n), Err(Invalid::Index));
        words[mid] |= 1 << 63;
        assert_eq!(repack::repack(&words, n), Err(Invalid::Padding(mid)));
        words.push(0);
        assert_eq!(repack::repack(&words, n), Err(Invalid::Length));
        assert_eq!(repack::repack(&words, 1), Err(Invalid::Single));
        assert_eq!(repack::repack(&words, 257), Err(Invalid::Palette));
    }
}

#[test]
fn palette_roundtrip_and_non_crossing_words() {
    // Five-bit indices leave four unused high bits per word.
    let indices: Vec<_> = (0..CELLS).map(|i| (i % 17) as u8).collect();
    let data = pack(&indices, 17);
    assert_eq!(data.len(), CELLS.div_ceil(12));
    assert!(data.iter().all(|v| v >> 60 == 0));
    assert_eq!(unpack(&data, 17).unwrap(), indices);
    assert!(unpack(&data[..data.len() - 1], 17).is_err());
    let mut bad = data.clone();
    bad[0] |= 1 << 63;
    assert!(unpack(&bad, 17).is_err());
    bad = data;
    bad[0] |= 31;
    assert!(unpack(&bad, 17).is_err());
    assert!(unpack(&[0], 1).is_err());
    assert!(unpack(&[], 0).is_err());
}
