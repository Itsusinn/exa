use super::codec::{pack, unpack, Invalid};
use super::*;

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

fn old_states(blocks: &[u8]) -> BlockStates {
    let mut palette = blocks.to_vec();
    palette.sort_unstable();
    palette.dedup();
    let tags: Vec<_> = blocks
        .iter()
        .map(|v| palette.binary_search(v).unwrap() as u8)
        .collect();
    BlockStates {
        data: reference(&tags, palette.len()),
        palette: palette.iter().map(|&v| IDS[v as usize].into()).collect(),
    }
}

#[test]
fn all_disk_widths_match_reference_and_reject_bad_words() {
    for n in 1usize..=256 {
        let tags: Vec<_> = (0..BLOCKS).map(|i| ((i * 257 + 13) % n) as u8).collect();
        let words = pack(&tags, n);
        assert_eq!(words, reference(&tags, n));
        assert_eq!(unpack(&words, n).unwrap(), tags);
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
            let count = slots.min(BLOCKS - w * slots);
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
        let mut tags = [0; BLOCKS];
        for (i, x) in tags.iter_mut().enumerate() {
            if (i * 73 + 7) % 29 < 11 || i == BLOCKS - 1 {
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
        let mut words = reference(&[0; BLOCKS], n);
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
fn stable_names_order_and_legacy_bytes() {
    for n in 1..=IDS.len() {
        let blocks: Vec<_> = (0..BLOCKS).map(|i| (IDS.len() - 1 - i % n) as u8).collect();
        let states = BlockStates::capture(&blocks).unwrap();
        let old = old_states(&blocks);
        assert_eq!(states, old);
        assert_eq!(
            rkyv::to_bytes::<Error>(&states).unwrap().as_slice(),
            rkyv::to_bytes::<Error>(&old).unwrap().as_slice()
        );
        assert_eq!(states.restore().unwrap(), blocks);
    }
    for blocks in [
        vec![0; BLOCKS - 1],
        vec![0; BLOCKS + 1],
        vec![IDS.len() as u8; BLOCKS],
    ] {
        assert_eq!(
            BlockStates::capture(&blocks).unwrap_err().to_string(),
            "invalid runtime section"
        );
    }
    let mut states = BlockStates {
        palette: vec![IDS[1].into(), IDS[0].into()],
        data: vec![0; BLOCKS / 16],
    };
    states.data[0] = 0x10;
    assert_eq!(&states.restore().unwrap()[..3], &[1, 0, 1]);
    states.palette[1] = IDS[1].into();
    assert_eq!(
        states.restore().unwrap_err().to_string(),
        "duplicate block state"
    );
    states.palette[1] = "not-a-block".into();
    assert_eq!(
        states.restore().unwrap_err().to_string(),
        "unknown block state"
    );
}

#[test]
fn mapped_payload_matches_reference_and_rejects_semantic_corruption() {
    let root = Path::new(env!("CARGO_MANIFEST_DIR")).join("../../target/chunk-tests");
    std::fs::create_dir_all(&root).unwrap();
    let dir = tempfile::tempdir_in(root).unwrap();
    let mut grid = Grid::unknown();
    let ids: Vec<_> = (0..IDS.len() as u8)
        .rev()
        .filter(|&id| !exa_protocol::container_block(id))
        .take(17)
        .collect();
    for y in (0..exa_protocol::WORLD_HEIGHT).step_by(16) {
        let blocks: Vec<_> = (0..BLOCKS).map(|i| ids[(i + y as usize) % 17]).collect();
        assert!(grid.apply_chunk([-16, y, 32], &blocks));
    }
    let archive = ChunkArchive::capture(
        &grid,
        &BTreeMap::new(),
        &[],
        0,
        uuid::Uuid::nil().to_string(),
        1,
    )
    .unwrap();
    let mut old = archive.clone();
    for section in &mut old.chunks[0].sections {
        section.block_states = old_states(&grid.chunk([-16, section.y * 16, 32]));
    }
    let path = dir.path().join("roundtrip.rkyv");
    write_new(&path, &archive).unwrap();
    let bytes = std::fs::read(&path).unwrap();
    assert_eq!(&bytes[..8], b"DNGCHK01");
    assert_eq!(
        &bytes[16..],
        rkyv::to_bytes::<Error>(&old).unwrap().as_slice()
    );
    assert_eq!(read(&path).unwrap().restore().unwrap().terrain, grid);

    // Bypass write_new's semantic validation only to feed valid rkyv with bad tags to read.
    for (case, expected) in [
        (0, "nonzero packed padding at word 341"),
        (1, "palette index out of bounds"),
        (2, "invalid packed block data length"),
        (3, "nonzero packed padding at word 42"),
        (4, "palette index out of bounds"),
    ] {
        let mut bad = old.clone();
        let data = &mut bad.chunks[0].sections[0].block_states.data;
        match case {
            0 => *data.last_mut().unwrap() |= 1 << 20,
            1 => *data.last_mut().unwrap() |= 31 << 15,
            2 => {
                data.pop();
                data[0] = u64::MAX;
            }
            _ => {
                data[42] = if case == 3 { u64::MAX } else { 17 };
                data[43] = u64::MAX;
            }
        }
        let path = dir.path().join(format!("bad-{case}.rkyv"));
        assert_eq!(write_new(&path, &bad).unwrap_err().to_string(), expected);
        assert!(!path.exists());
        archive_io::write_new(&path, MAGIC, &rkyv::to_bytes::<Error>(&bad).unwrap()).unwrap();
        let before = std::fs::read(&path).unwrap();
        assert_eq!(read(&path).unwrap_err().to_string(), expected);
        assert_eq!(std::fs::read(&path).unwrap(), before);
    }
}
