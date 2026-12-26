use super::*;
use exa_model::{CHUNK_EDGE, WORLD_LIMIT};
use std::collections::BTreeSet;

pub(super) fn flat(_: Xz) -> Option<TownSurface> {
    Some(TownSurface {
        height: 38,
        water: false,
        protected: false,
    })
}

#[test]
fn column_lookup_matches_inclusive_reservations_on_both_sides_of_zero() {
    let planner = TownPlanner::new(12345, |_| panic!("geometry only"), |_| panic!("no terrain"));
    for region in [[-2, 1], [-1, -1], [0, 0], [1, -1], [12, 37]] {
        let site = planner.candidate(region).unwrap();
        assert_eq!(site.region, region);
        let [min, max] = site.bounds();
        let origin = region.map(|v| v * TOWN_REGION_EDGE);
        for (c, start) in site.center.into_iter().zip(origin) {
            assert!(c - 79 >= start + 4);
            assert!(c + 79 < start + TOWN_REGION_EDGE - 4);
        }
        let columns = TOWN_REGION_EDGE / CHUNK_EDGE;
        for x in 0..columns {
            for z in 0..columns {
                let col = [region[0] * columns + x, region[1] * columns + z];
                let overlaps = (0..2).all(|i| {
                    let start = col[i] * CHUNK_EDGE;
                    start + CHUNK_EDGE > min[i] && start <= max[i]
                });
                assert_eq!(planner.candidate_for_column(col), overlaps.then_some(site));
            }
        }
    }
    let last = WORLD_LIMIT / TOWN_REGION_EDGE;
    for bad in [i32::MIN, -last - 1, last, i32::MAX] {
        assert!(planner.candidate([bad, 0]).is_none());
        assert!(planner.layout([0, bad]).is_none());
    }
    let edge = WORLD_LIMIT / CHUNK_EDGE;
    for bad in [i32::MIN, -edge - 1, edge, i32::MAX] {
        assert!(planner.candidate_for_column([bad, bad]).is_none());
    }
}

fn validate(layout: &TownLayout, center: Xz) {
    assert!((97..=159).contains(&(2 * layout.radius + 1)));
    assert!((8..=18).contains(&layout.lots.len()));
    assert!((3..=6).contains(&layout.exits.len()));
    let inside = |p: Xz| (0..2).all(|i| (p[i] - center[i]).abs() <= layout.radius);
    let roads: Road = layout.roads.iter().map(|&[x, y, z]| ([x, z], y)).collect();
    assert_eq!(roads.len(), layout.roads.len());
    assert!(roads.keys().all(|&p| inside(p)));
    // Flood from the town center using only cardinal steps of at most one block.
    let mut reached = BTreeSet::new();
    let mut todo = vec![center];
    while let Some(p) = todo.pop() {
        if !reached.insert(p) {
            continue;
        }
        for dir in FACING {
            let q = offset(p, dir, 1);
            if let Some(&h) = roads.get(&q) {
                assert!(roads[&p].abs_diff(h) <= 1);
                todo.push(q);
            }
        }
    }
    assert_eq!(reached.len(), roads.len());
    for exit in &layout.exits {
        let [x, y, z] = exit.at;
        assert_eq!(roads[&[x, z]], y);
        assert!(FACING.contains(&exit.outward));
        assert!(!inside(offset([x, z], exit.outward, 1)));
        let [dx, dz] = exit.outward;
        for shift in -1..=1 {
            assert_eq!(roads[&offset([x, z], [-dz, dx], shift)], y);
        }
    }
    let mut templates = BTreeSet::new();
    for lot in &layout.lots {
        templates.insert(lot.usage.template());
        let [x, y, z] = lot.origin;
        let rotate = |mut p: Xz| {
            for _ in 0..lot.rotation {
                p = [-p[1], p[0]];
            }
            [x + p[0], z + p[1]]
        };
        assert!(lot.rotation < 4);
        assert_eq!(lot.entrance, point(rotate([0, 4]), y));
        assert_eq!(lot.street, point(rotate([0, 7]), y));
        assert_eq!(roads[&rotate([0, 7])], y);
        let half = match lot.usage.template() {
            "cottage" | "clinic" => 5,
            "warehouse" | "grocer" => 6,
            _ => panic!("unknown template"),
        };
        for u in -half..=half {
            for v in -5..=6 {
                let p = rotate([u, v]);
                assert!(inside(p));
                assert!((0..2).all(|i| (lot.min[i]..=lot.max[i]).contains(&p[i])));
                assert!(reached.insert(p), "lot/road or lot/lot collision at {p:?}");
            }
        }
    }
    assert_eq!(templates.len(), 4);
}

#[test]
fn seeded_layouts_are_reproducible_connected_and_disjoint() {
    let mut turns = BTreeSet::new();
    let mut plans = BTreeSet::new();
    for seed in 0..48 {
        let center = if seed % 2 == 0 {
            [-315, -401]
        } else {
            [333, 123]
        };
        let mut count = 0;
        let layout = plan_town(seed, center, |p| {
            count += 1;
            flat(p)
        })
        .unwrap();
        assert!(count <= 9846);
        assert_eq!(Some(&layout), plan_town(seed, center, flat).as_ref());
        validate(&layout, center);
        turns.extend(layout.lots.iter().map(|lot| lot.rotation));
        plans.insert((layout.radius, layout.exits.len(), layout.lots.len()));
    }
    assert_eq!(turns.len(), 4);
    assert!(plans.len() > 12);
}

#[test]
fn fixed_seed_keeps_staggered_exits_and_ordered_lots() {
    use BuildingUse::*;
    let mut samples = 0;
    let layout = plan_town(232, [0, 0], |p| {
        samples += 1;
        flat(p)
    })
    .unwrap();
    assert_eq!(layout.radius, 79);
    assert_eq!(layout.roads.len(), 1413);
    assert!(layout.roads.windows(2).all(|pair| pair[0] < pair[1]));
    assert_eq!(samples, 2565);
    assert_eq!(
        layout.exits.iter().map(|exit| exit.at).collect::<Vec<_>>(),
        [
            [-79, 38, 0],
            [79, 38, 0],
            [2, 38, 79],
            [18, 38, 79],
            [29, 38, -79],
            [-23, 38, -79]
        ]
    );
    assert_eq!(
        layout
            .lots
            .iter()
            .map(|lot| (lot.usage, lot.origin, lot.rotation))
            .collect::<Vec<_>>(),
        [
            (Home, [10, 38, 30], 3),
            (Grocer, [10, 38, 63], 3),
            (Clinic, [26, 38, 45], 1),
            (Warehouse, [60, 38, -8], 0),
            (Home, [27, 38, 8], 2),
            (Home, [-6, 38, 26], 3),
            (Home, [43, 38, 8], 2),
            (Home, [-15, 38, -59], 1),
        ]
    );
}

#[test]
fn unavailable_last_shoulder_retries_same_bank_without_leaving_a_strip() {
    let mut samples = 0;
    let layout = plan_town(232, [0, 0], |p| {
        samples += 1;
        if p == [1, 79] {
            None
        } else {
            flat(p)
        }
    })
    .unwrap();
    assert_eq!(samples, 2565 + 78 * 3);
    assert_eq!(
        layout.exits[2..]
            .iter()
            .map(|exit| exit.at)
            .collect::<Vec<_>>(),
        [[18, 38, 79], [-49, 38, 79], [29, 38, -79], [-23, 38, -79]]
    );
    assert!(layout
        .roads
        .iter()
        .all(|&[x, _, z]| z < 2 || !(1..=3).contains(&x)));
    validate(&layout, [0, 0]);
}

#[test]
fn six_failed_branches_stop_before_any_frontage_is_sampled() {
    let last_shoulders = [
        [1, 79],
        [17, 79],
        [-50, 79],
        [30, -79],
        [-22, -79],
        [-2, -79],
    ];
    let mut failures = Vec::new();
    let mut samples = 0;
    let layout = plan_town(232, [0, 0], |p| {
        samples += 1;
        if last_shoulders.contains(&p) {
            failures.push(p);
            None
        } else {
            flat(p)
        }
    });
    assert!(layout.is_none());
    assert_eq!(failures, last_shoulders);
    assert_eq!(samples, 159 * 3 + 6 * 78 * 3);
}

#[test]
fn failed_first_plot_retries_required_uses_on_the_next_frontages() {
    let layout = plan_town(232, [0, 0], |p| if p == [16, 35] { None } else { flat(p) }).unwrap();
    use BuildingUse::*;
    assert_eq!(
        layout.lots[..4]
            .iter()
            .map(|lot| (lot.usage, lot.origin))
            .collect::<Vec<_>>(),
        [
            (Home, [10, 38, 63]),
            (Grocer, [10, 38, 27]),
            (Clinic, [26, 38, 45]),
            (Warehouse, [60, 38, -8])
        ]
    );
    validate(&layout, [0, 0]);
}

#[test]
fn only_first_48_of_50_frontages_are_sampled_when_all_plots_fail() {
    let layout = plan_town(232, [0, 0], flat).unwrap();
    let mut attempts = Vec::new();
    let result = plan_town(232, [0, 0], |[x, z]| {
        if layout.roads.binary_search(&[x, 38, z]).is_ok() {
            flat([x, z])
        } else {
            attempts.push([x, z]);
            None
        }
    });
    assert!(result.is_none());
    assert_eq!(attempts.len(), 48);
    assert_eq!(attempts.last(), Some(&[-11, 38]));
}

#[test]
fn grading_tracks_hills_locally() {
    let height = |[x, z]: Xz| 42 + x.div_euclid(21) + z.div_euclid(24);
    let layout = plan_town(42, [0, 0], |p| {
        Some(TownSurface {
            height: height(p),
            ..flat(p)?
        })
    })
    .unwrap();
    validate(&layout, [0, 0]);
    let mut levels = BTreeSet::new();
    for lot in &layout.lots {
        levels.insert(lot.origin[1]);
        for x in lot.min[0]..=lot.max[0] {
            for z in lot.min[1]..=lot.max[1] {
                assert!(height([x, z]).abs_diff(lot.origin[1]) <= 2);
            }
        }
    }
    assert!(levels.len() > 1);
    assert!(layout
        .roads
        .iter()
        .all(|&[x, y, z]| height([x, z]).abs_diff(y) <= 1));
}

#[test]
fn rejected_main_road_leaves_no_cells_and_alternate_axis_is_tried() {
    let center = [-94, 26];
    let before = plan_town(6, center, flat).unwrap();
    let end = before.exits[1];
    let [x, _, z] = end.at;
    let [dx, dz] = end.outward;
    let wet = [x - dz, z + dx]; // Last lateral cell, not the centerline.
    let after = plan_town(6, center, |p| {
        Some(TownSurface {
            water: p == wet,
            ..flat(p)?
        })
    })
    .unwrap();
    validate(&after, center);
    assert_ne!(after.exits[1].outward, end.outward);
    assert!(after.roads.iter().all(|&[x, _, z]| [x, z] != wet));
}

#[test]
fn even_one_block_under_an_eave_can_veto_a_lot() {
    let before = plan_town(23, [0, 0], flat).unwrap();
    let blocked = before.lots[0].min;
    for (water, protected) in [(true, false), (false, true), (false, false)] {
        let after = plan_town(23, [0, 0], |p| {
            if p == blocked {
                Some(TownSurface {
                    height: if water || protected { 38 } else { 40 },
                    water,
                    protected,
                })
            } else {
                flat(p)
            }
        })
        .unwrap();
        validate(&after, [0, 0]);
        assert!(after
            .lots
            .iter()
            .all(|lot| (0..2).any(|i| blocked[i] < lot.min[i] || blocked[i] > lot.max[i])));
    }
}

#[test]
fn reservations_can_touch_world_edges_but_cannot_cross_them() {
    // Each seed draws radius 79 at its respective center.
    let [x, z] = [-WORLD_LIMIT + 79, WORLD_LIMIT - 80];
    let layout = plan_town(40, [x, z], flat).unwrap();
    assert_eq!(layout.radius, 79);
    assert!(layout.exits.iter().any(|exit| exit.at[0] == -WORLD_LIMIT));
    assert!(layout
        .exits
        .iter()
        .any(|exit| exit.at[2] == WORLD_LIMIT - 1));
    for (seed, center) in [(42, [x - 1, z]), (30, [x, z + 1])] {
        assert!(plan_town(seed, center, |_| panic!("out of world")).is_none());
    }
}

#[test]
fn boundary_sample_coverage_includes_shoulders_roofs_and_porches() {
    let center = [-WORLD_LIMIT + 79, WORLD_LIMIT - 80];
    let mut visited = BTreeSet::new();
    let layout = plan_town(u64::MAX, center, |p| {
        assert!(p.iter().all(|v| (-WORLD_LIMIT..WORLD_LIMIT).contains(v)));
        visited.insert(p);
        flat(p)
    })
    .unwrap();
    validate(&layout, center);
    for [x, _, z] in layout.roads {
        assert!(visited.contains(&[x, z]));
    }
    for lot in layout.lots {
        for x in lot.min[0]..=lot.max[0] {
            for z in lot.min[1]..=lot.max[1] {
                assert!(visited.contains(&[x, z]));
            }
        }
    }
}

#[test]
fn invalid_sites_are_skipped_without_partial_results() {
    for n in [i32::MIN, -WORLD_LIMIT, WORLD_LIMIT - 1, i32::MAX] {
        assert!(plan_town(1, [0, n], |_| panic!("out of world")).is_none());
        assert!(plan_town(1, [n, 0], |_| panic!("out of world")).is_none());
    }
    for h in [i32::MIN, 0, WORLD_HEIGHT - 10, i32::MAX] {
        assert!(plan_town(1, [0, 0], |p| Some(TownSurface {
            height: h,
            ..flat(p)?
        }))
        .is_none());
    }
    assert!(plan_town(1, [0, 0], |_| None).is_none());
    assert!(plan_town(1, [0, 0], |p| Some(TownSurface {
        water: true,
        ..flat(p)?
    }))
    .is_none());
    assert!(plan_town(1, [0, 0], |p| Some(TownSurface {
        protected: true,
        ..flat(p)?
    }))
    .is_none());
    assert!(plan_town(1, [0, 0], |[x, z]| Some(TownSurface {
        height: 40 + (x + z).rem_euclid(2) * 8,
        ..flat([x, z])?
    }))
    .is_none());
    // Every step alone is legal, but the continuous grade is too steep.
    assert!(plan_town(1, [0, 0], |[x, z]| Some(TownSurface {
        height: 54 + (x + z).div_euclid(2),
        ..flat([x, z])?
    }))
    .is_none());
    // Narrow dry cross admits through roads, but cannot supply eight lots.
    assert!(plan_town(1, [0, 0], |[x, z]| Some(TownSurface {
        water: x.abs() > 4 && z.abs() > 4,
        ..flat([x, z])?
    }))
    .is_none());
}
