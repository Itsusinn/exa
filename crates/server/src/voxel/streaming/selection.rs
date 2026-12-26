//! Select one operation from the latest position and successfully queued columns.
use exa_protocol::{column_at, NearColumns, MAX_LOADED_COLUMNS, SECTIONS_PER_COLUMN, VIEW_RADIUS};
use std::{collections::BTreeSet, sync::LazyLock};

// Translation preserves the absolute column tie-break, even after clipping.
static LOAD_OFFSETS: LazyLock<[[i32; 2]; MAX_LOADED_COLUMNS]> = LazyLock::new(|| {
    let width = 2 * VIEW_RADIUS + 1;
    let mut offsets = std::array::from_fn(|i| {
        let i = i as i32;
        [i / width - VIEW_RADIUS, i % width - VIEW_RADIUS]
    });
    offsets.sort_unstable_by_key(|&[x, z]| (x.abs().max(z.abs()), x * x + z * z, [x, z]));
    offsets
});

#[derive(Debug, PartialEq, Eq)]
pub(super) enum StreamStep {
    Idle,
    Unload(Vec<[i32; 2]>),
    Load([i32; 2]),
}

pub(super) fn select(position: [f32; 3], sent: &BTreeSet<[i32; 2]>, budget: usize) -> StreamStep {
    if budget == 0 {
        return StreamStep::Idle;
    }
    let Some(near) = NearColumns::at(position) else {
        return StreamStep::Idle;
    };
    let obsolete: Vec<_> = sent
        .iter()
        .copied()
        .filter(|&column| !near.contains(column))
        .take(budget)
        .collect();
    if !obsolete.is_empty() {
        return StreamStep::Unload(obsolete);
    }
    // Every sent column is in range, so matching counts prove full coverage.
    if sent.len() == near.column_count() || budget < SECTIONS_PER_COLUMN {
        return StreamStep::Idle;
    }
    let [x, z] = column_at(position);
    let next = LOAD_OFFSETS
        .iter()
        .map(|[dx, dz]| [x + dx, z + dz])
        .find(|&column| near.contains(column) && !sent.contains(&column))
        .expect("incomplete near coverage has a missing column");
    StreamStep::Load(next)
}

#[cfg(test)]
mod tests {
    use super::*;
    use exa_protocol::{valid_column, CHUNK_EDGE, WORLD_LIMIT};

    // Reference the original per-view sort, including its absolute tie-break.
    fn sorted_columns([x, z]: [i32; 2]) -> Vec<[i32; 2]> {
        let mut columns = Vec::new();
        for dz in -VIEW_RADIUS..=VIEW_RADIUS {
            for dx in -VIEW_RADIUS..=VIEW_RADIUS {
                let column = [x + dx, z + dz];
                if valid_column(column) {
                    columns.push(column);
                }
            }
        }
        columns.sort_by_key(|&column| {
            let dx = column[0] - x;
            let dz = column[1] - z;
            (dx.abs().max(dz.abs()), dx * dx + dz * dz, column)
        });
        columns
    }

    #[test]
    fn every_load_matches_sorted_columns_at_negative_seams_edges_and_corners() {
        let edge = WORLD_LIMIT as f32;
        let axis = [
            -edge,
            -edge + CHUNK_EDGE as f32,
            -16.,
            -0.5,
            0.,
            edge - 33.,
            edge - 0.5,
        ];
        for x in axis {
            for z in axis {
                let position = [x, -1., z];
                let mut sent = BTreeSet::new();
                for column in sorted_columns(column_at(position)) {
                    assert_eq!(
                        select(position, &sent, SECTIONS_PER_COLUMN - 1),
                        StreamStep::Idle
                    );
                    assert_eq!(
                        select(position, &sent, SECTIONS_PER_COLUMN),
                        StreamStep::Load(column)
                    );
                    sent.insert(column);
                }
                assert_eq!(
                    select(position, &sent, SECTIONS_PER_COLUMN),
                    StreamStep::Idle
                );
            }
        }
    }

    #[test]
    fn equal_counts_do_not_skip_obsolete_columns_or_exceed_unload_budget() {
        let sent = BTreeSet::from_iter(sorted_columns([-1, -1]));
        let target = sorted_columns([0, 0]);
        let obsolete: Vec<_> = sent
            .iter()
            .filter(|c| !target.contains(c))
            .copied()
            .collect();
        for budget in 0..=SECTIONS_PER_COLUMN {
            let expected = if budget == 0 {
                StreamStep::Idle
            } else {
                StreamStep::Unload(obsolete[..budget].to_vec())
            };
            assert_eq!(select([0.; 3], &sent, budget), expected);
        }
    }
}
