//! Independently reconstruct non-overlapping square coverage from selected resident tickets.
use anyhow::{ensure, Context, Result};
use exa_client_runtime::terrain::{Coverage, Frame, Report, Ticket};
use exa_protocol::DistantTileKey as Tile;
use std::collections::{BTreeMap, BTreeSet};

fn ancestor(key: Tile, stride: u8) -> Tile {
    let side = i32::from(stride) * 16;
    Tile {
        origin: key.origin.map(|x| x.div_euclid(side) * side),
        stride,
    }
}

#[derive(Default)]
struct Cut {
    near: BTreeMap<Tile, u8>,
    far: BTreeSet<Tile>,
}

impl Cut {
    fn add(&mut self, ticket: Ticket) -> Result<()> {
        match ticket {
            Ticket::Near {
                origin: [x, y, z], ..
            } => {
                ensure!((0..128).contains(&y) && y % 16 == 0);
                let rows = self
                    .near
                    .entry(Tile {
                        origin: [x, z],
                        stride: 1,
                    })
                    .or_default();
                let bit = 1u8 << (y / 16);
                ensure!(*rows & bit == 0);
                *rows |= bit;
            }
            Ticket::Far { tile, .. } => ensure!(self.far.insert(tile)),
        }
        Ok(())
    }

    fn verify(&self, center: [i32; 2], roots: &[Tile], settled: bool) -> Result<(usize, usize)> {
        let mut areas: BTreeMap<_, usize> = roots.iter().copied().map(|k| (k, 0)).collect();
        let guard = |tile: Tile| {
            let [x, z] = tile.origin.map(|v| v.div_euclid(16));
            let width = i32::from(tile.stride);
            x <= center[0] + 4
                && x + width > center[0] - 4
                && z <= center[1] + 4
                && z + width > center[1] - 4
        };
        for &key in &self.far {
            ensure!(
                key.stride == 1 || !guard(key),
                "Coarse tile over guard: {key:?}"
            );
            let root = ancestor(key, 32);
            *areas.get_mut(&root).context("Selected tile outside plan")? +=
                usize::from(key.stride).pow(2);
        }
        for &key in self.far.iter().chain(self.near.keys()) {
            for stride in [1, 2, 4, 8, 16, 32] {
                if stride > key.stride || stride == 1 && self.near.contains_key(&key) {
                    ensure!(
                        !self.far.contains(&ancestor(key, stride)),
                        "Overlapping tile {key:?}"
                    );
                }
            }
        }
        for (&key, &mask) in &self.near {
            if mask == u8::MAX
                && settled
                && key
                    .origin
                    .into_iter()
                    .zip(center)
                    .all(|(v, c)| v.div_euclid(16).abs_diff(c) <= 3)
            {
                *areas
                    .get_mut(&ancestor(key, 32))
                    .context("Near column outside plan")? += 1;
            }
        }
        ensure!(areas.values().all(|&n| n <= 1024));
        Ok((
            areas.values().sum(),
            areas.values().filter(|&&n| n == 1024).count(),
        ))
    }
}

pub(crate) fn audit(frame: &Frame<'_>, center: [i32; 2], roots: &[Tile], r: &Report) -> Result<()> {
    // Reconstruct the 9x9 root lattice from the stream center without using the plan builder.
    let [cx, cz] = center.map(|v| v.div_euclid(32));
    let unique: BTreeSet<_> = roots.iter().copied().collect();
    ensure!(roots.len() == 81 && unique.len() == 81);
    for x in cx - 4..=cx + 4 {
        for z in cz - 4..=cz + 4 {
            ensure!(unique.contains(&Tile {
                origin: [x * 512, z * 512],
                stride: 32
            }));
        }
    }
    let mut cut = Cut::default();
    for item in frame.visible() {
        cut.add(item.ticket)?;
    }
    let settled = r.level.is_some() && r.fallback_sections == 0;
    let totals = cut.verify(center, roots, settled)?;
    if settled {
        ensure!(
            totals == (r.covered_columns, r.roots_covered),
            "Coverage mismatch: {totals:?} {r:?}"
        );
        ensure!(cut.near.len() == 49 && cut.near.values().all(|&v| v == u8::MAX));
    }
    if r.level == Some(Coverage::Full) {
        ensure!(
            totals == (82944, 81)
                && r.guard_current == 81
                && (center != [-12, 0] || r.wanted == 581)
                && r.received == r.wanted
                && r.uploaded == r.wanted
                && r.outdated == 0
        );
        ensure!(frame.work == Default::default() && r.fallback_sections == 0 && r.staged == 0);
    }
    Ok(())
}

#[test]
fn negative_roots_reject_overlapping_parent_partial_and_coarse_guard() {
    let parent = Tile {
        origin: [-512, 0],
        stride: 32,
    };
    let tile = Tile {
        origin: [-192, 0],
        stride: 1,
    };
    let mut cut = Cut::default();
    cut.far.insert(tile);
    let check = |cut: &Cut, center| cut.verify(center, &[parent], false);
    assert_eq!(check(&cut, [-12, 0]).unwrap(), (1, 0));
    cut.near.insert(tile, 1);
    assert!(check(&cut, [-12, 0]).is_err());
    cut.near.clear();
    cut.far.insert(parent);
    assert!(check(&cut, [20, 0]).is_err());
    cut.far.remove(&tile);
    assert!(check(&cut, [-12, 0]).is_err());
    assert_eq!(check(&cut, [20, 0]).unwrap(), (1024, 1));
}
