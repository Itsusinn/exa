use super::*;
use exa_protocol::{AIR, CHEST, WORLD_HEIGHT};

fn terrain(columns: &[[i32; 2]]) -> Grid {
    let mut grid = Grid::unknown();
    for &[x, z] in columns {
        for y in (0..WORLD_HEIGHT).step_by(16) {
            assert!(grid.apply_chunk([x * 16, y, z * 16], &[AIR; BLOCKS]));
        }
    }
    grid
}

fn chest(position: [i32; 3], revision: u64) -> ContainerSnapshot {
    ContainerSnapshot {
        position,
        revision,
        items: vec![InventoryEntry {
            instance: None,
            item_id: "exa:supplies".into(),
            quantity: 3,
        }],
    }
}

fn item(id: u32, x: f32, z: f32) -> GroundItem3d {
    GroundItem3d {
        id,
        position: [x, 7.0, z],
        item_id: "exa:water".into(),
        instance: None,
    }
}

#[test]
fn signed_columns_match_expected_archive_and_bytes_in_input_order() {
    let mut grid = terrain(&[[-2, 0], [1, -1], [-1, -1], [0, -2]]);
    // Map keys control iteration only. Values determine the destination column.
    let containers = BTreeMap::from([
        ([3, 0, 0], chest([-16, 127, -1], 2)),
        ([2, 0, 0], chest([16, 8, -12], 4)),
        ([1, 0, 0], chest([-1, 4, -16], 8)),
    ]);
    for c in containers.values() {
        grid.set(c.position, CHEST);
    }
    let items = [
        item(42, -0.25, -16.0),
        item(35, 0.0, -16.25),
        item(11, -16.0, -0.125),
        item(8, 16.0, -1.0),
        item(7, 15.75, -32.0),
    ];
    let generation = uuid::Uuid::nil().to_string();
    let actual =
        ChunkArchive::capture(&grid, &containers, &items, 91, generation.clone(), 123).unwrap();

    // Specify membership and order directly, independent of coordinate conversion and lookup.
    let chunk = |x, z, chests: &[([i32; 3], u64)], ground: &[usize]| Chunk {
        data_version: DATA_VERSION,
        x_pos: x,
        z_pos: z,
        y_pos: 0,
        status: "game:full".into(),
        last_update: 123,
        sections: (0..WORLD_HEIGHT / 16)
            .map(|y| Section {
                y,
                block_states: BlockStates::capture(&grid.chunk([x * 16, y * 16, z * 16])).unwrap(),
            })
            .collect(),
        block_entities: chests
            .iter()
            .map(|&(position, revision)| BlockEntity {
                id: "game:chest".into(),
                position,
                revision,
                items: vec![ItemStack {
                    slot: 0,
                    id: "exa:supplies".into(),
                    count: 3,
                }],
            })
            .collect(),
        entities: ground
            .iter()
            .map(|&i| ItemEntity {
                id: items[i].id,
                position: items[i].position,
                item: "exa:water".into(),
            })
            .collect(),
    };
    let expected = ChunkArchive {
        data_version: DATA_VERSION,
        size: [0, WORLD_HEIGHT, 0],
        seed: 91,
        generation,
        last_update: 123,
        chunks: vec![
            chunk(0, -2, &[], &[1, 4]),
            chunk(-1, -1, &[([-1, 4, -16], 8), ([-16, 127, -1], 2)], &[0, 2]),
            chunk(1, -1, &[([16, 8, -12], 4)], &[3]),
            chunk(-2, 0, &[], &[]),
        ],
    };
    assert_eq!(actual, expected);
    assert_eq!(
        rkyv::to_bytes::<Error>(&actual).unwrap().as_slice(),
        rkyv::to_bytes::<Error>(&expected).unwrap().as_slice()
    );
}

#[test]
fn missing_sections_precede_bad_blocks_then_outside_entities_then_metadata() {
    let mut grid = terrain(&[[-1, 0], [1, 0]]);
    grid.set([-1, 0, 0], u8::MAX);
    let missing = grid.blocks.remove(&[16, 32, 0]).unwrap();
    let error = |grid: &Grid| {
        ChunkArchive::capture(
            grid,
            &BTreeMap::new(),
            &[item(1, 0.0, 0.0)],
            0,
            String::new(),
            u64::MAX,
        )
        .unwrap_err()
        .to_string()
    };
    assert_eq!(error(&grid), "invalid world grid length");
    grid.blocks.insert([16, 32, 0], missing);
    assert_eq!(error(&grid), "invalid runtime section");
    grid.set([-1, 0, 0], AIR);
    assert_eq!(error(&grid), "entities outside saved world");
    grid = terrain(&[[0, 0]]);
    assert_eq!(error(&grid), "unsupported chunk archive metadata");
}

#[test]
fn capture_rejects_unmatched_entities_and_still_validates_matched_ones() {
    let grid = terrain(&[[0, 0]]);
    let capture = |grid: &Grid, containers: &BTreeMap<_, _>, items: &[GroundItem3d]| {
        ChunkArchive::capture(grid, containers, items, 0, uuid::Uuid::nil().to_string(), 0)
    };
    let empty = BTreeMap::new();
    assert!(capture(&Grid::unknown(), &empty, &[])
        .unwrap()
        .chunks
        .is_empty());
    let outside = BTreeMap::from([([0, 0, 0], chest([-1, 1, 0], 1))]);
    let inside = item(1, 0.0, 0.0);
    for result in [
        capture(&grid, &outside, &[]),
        capture(&grid, &empty, &[inside.clone(), item(2, 0.0, -0.25)]),
        capture(&grid, &empty, &[item(3, f32::INFINITY, 0.0)]),
        capture(&Grid::unknown(), &empty, std::slice::from_ref(&inside)),
    ] {
        assert_eq!(
            result.unwrap_err().to_string(),
            "entities outside saved world"
        );
    }
    // NaN casts to column zero, so restore must reject it after assignment.
    for result in [
        capture(&grid, &empty, &[inside.clone(), inside]),
        capture(&grid, &empty, &[item(4, f32::NAN, 0.0)]),
    ] {
        assert_eq!(
            result.unwrap_err().to_string(),
            "invalid ground item entity"
        );
    }
}
