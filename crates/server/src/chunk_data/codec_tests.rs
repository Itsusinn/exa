use super::*;

pub(super) fn old_states(blocks: &[u8]) -> BlockStates {
    let mut palette = blocks.to_vec();
    palette.sort_unstable();
    palette.dedup();
    let tags: Vec<_> = blocks
        .iter()
        .map(|v| palette.binary_search(v).unwrap() as u8)
        .collect();
    // The previous v3 writer sorted the used block IDs and filled words slot by slot.
    let width = palette.len().next_power_of_two().ilog2().max(4) as usize;
    let per_word = 64 / width;
    let mut data = Vec::new();
    if palette.len() > 1 {
        data.resize(BLOCKS.div_ceil(per_word), 0);
        for (i, &tag) in tags.iter().enumerate() {
            data[i / per_word] |= u64::from(tag) << (i % per_word * width);
        }
    }
    BlockStates {
        data,
        palette: palette.iter().map(|&v| IDS[v as usize].into()).collect(),
    }
}

#[test]
fn stable_names_order_and_legacy_bytes() {
    let mut grid = Grid::unknown();
    let origin = [0; 3];
    for n in 1..=IDS.len() {
        let blocks: Vec<_> = (0..BLOCKS).map(|i| (IDS.len() - 1 - i % n) as u8).collect();
        assert!(grid.apply_chunk(origin, &blocks));
        let raw = &grid.blocks[&origin];
        let packed = raw.compact().unwrap();
        let states = BlockStates::capture(&packed).unwrap();
        let old = old_states(&blocks);
        assert_eq!(BlockStates::capture(raw).unwrap(), old);
        assert_eq!(states, old);
        assert_eq!(
            rkyv::to_bytes::<Error>(&states).unwrap().as_slice(),
            rkyv::to_bytes::<Error>(&old).unwrap().as_slice()
        );
        assert_eq!(states.restore().unwrap().0, blocks);
    }
    for blocks in [
        vec![0; BLOCKS - 1],
        vec![0; BLOCKS + 1],
        vec![IDS.len() as u8; BLOCKS],
    ] {
        assert!(codec::capture(exa_model::palette::SectionView::Raw(&blocks), IDS.len()).is_none());
    }
    let mut states = BlockStates {
        palette: vec![
            IDS[1].into(),
            IDS[0].into(),
            IDS[exa_protocol::CHEST as usize].into(),
        ],
        data: vec![0; BLOCKS / 16],
    };
    states.data[0] = 0x10;
    let (blocks, containers) = states.restore().unwrap();
    assert_eq!(&blocks[..3], &[1, 0, 1]);
    assert_eq!(containers, 0);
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
fn editing_out_a_tag_shrinks_the_disk_palette_and_word_width() {
    let mut grid = Grid::unknown();
    let origin = [0; 3];
    for n in [2, 17, 33] {
        let mut blocks = [0; BLOCKS];
        for (i, block) in blocks[..n].iter_mut().enumerate() {
            *block = (n - i - 1) as u8;
        }
        assert!(grid.apply_chunk(origin, &blocks));
        let packed = grid.blocks[&origin].compact().unwrap();
        grid.blocks.insert(origin, packed.into());
        grid.set(origin, 0);
        blocks[0] = 0;
        let edited = &grid.blocks[&origin];
        assert!(edited.is_compact());
        assert_eq!(BlockStates::capture(edited).unwrap(), old_states(&blocks));
    }
}

#[test]
fn mapped_payload_matches_reference_and_rejects_semantic_corruption() {
    let dir = crate::test_dir("chunk-tests");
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
    assert_eq!(read_restored(&path).unwrap().1.terrain, grid);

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
