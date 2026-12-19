use exa_protocol::{valid_distant_tile, DistantTileKey};

// Protocol 32 reference independent of production geometry, ID table and Vest.
fn legacy(key: DistantTileKey, blocks: &[u8]) -> bool {
    let len = match key.stride {
        1 => 32768,
        2 => 16384,
        4 | 8 | 16 | 32 => 8192,
        _ => return false,
    };
    let span = 16 * i32::from(key.stride);
    key.origin
        .iter()
        .all(|&v| v.rem_euclid(span) == 0 && (-32768..=32768 - span).contains(&v))
        && blocks.len() == len
        && blocks.iter().all(|&id| id < 57)
}

fn compare(key: DistantTileKey, blocks: &[u8]) {
    assert_eq!(
        valid_distant_tile(key, blocks),
        legacy(key, blocks),
        "{key:?}, {} bytes",
        blocks.len()
    );
}

#[test]
fn all_levels_and_both_axes_match_legacy_bounds() {
    let blocks = (0..57).cycle().take(32768).collect::<Vec<u8>>();
    for stride in 0..=u8::MAX {
        let span = 16 * i32::from(stride);
        let size = match stride {
            1 => 32768,
            2 => 16384,
            _ => 8192,
        };
        if !matches!(stride, 1 | 2 | 4 | 8 | 16 | 32) {
            for len in [8192, 16384, 32768] {
                compare(
                    DistantTileKey {
                        origin: [0, 0],
                        stride,
                    },
                    &blocks[..len],
                );
            }
            continue;
        }
        for v in [
            i32::MIN,
            -32768 - span,
            -32768,
            -32767,
            -span,
            -1,
            0,
            1,
            32768 - span,
            32768,
            i32::MAX,
        ] {
            for origin in [[v, 0], [0, v]] {
                compare(DistantTileKey { origin, stride }, &blocks[..size]);
            }
        }
    }
}

#[test]
fn truncation_suffix_and_bad_ids_match_legacy_at_every_level() {
    for stride in [1, 2, 4, 8, 16, 32] {
        let key = DistantTileKey {
            origin: [-32768, 32768 - 16 * i32::from(stride)],
            stride,
        };
        let n = 32768 / usize::from(stride.min(4));
        let mut blocks = vec![23; n + 1];
        for len in [0, n - 1, n, n + 1] {
            compare(key, &blocks[..len]);
        }
        for i in [0, n / 2, n - 1] {
            for id in [0, 23, 24, 51, 52, 56, 57, 127, 255] {
                blocks[i] = id;
                compare(key, &blocks[..n]);
            }
            blocks[i] = 23;
        }
    }
}
