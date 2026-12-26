use super::RoadSurface::*;
use super::*;
use std::collections::BTreeSet;

const WORLD: RoadBounds = RoadBounds {
    limit: 32_768,
    height: 128,
};

fn flat(_: i32, _: i32) -> RoadSurface {
    Land(30)
}

#[test]
fn canonical_long_route_and_negative_column_seams() {
    let a = [-323, 30, -16];
    let b = [269, 30, 83];
    let mut sampled = BTreeSet::new();
    let route = plan_road(987, a, b, WORLD, |x, z| {
        assert!(sampled.insert([x, z]));
        flat(x, z)
    })
    .unwrap();
    assert_eq!(route, plan_road(987, b, a, WORLD, flat).unwrap());
    assert!(sampled.len() <= MAX_SAMPLES);
    assert_eq!(route.centerline.first().unwrap().center.pos, a);
    assert_eq!(route.centerline.last().unwrap().center.pos, b);
    assert_eq!(route.centerline.len(), 692);
    for pair in route.centerline.windows(2) {
        assert_eq!(distance(pair[0].center.pos, pair[1].center.pos), 1);
    }
    let seam = plan_road(0, [-18, 30, -16], [1, 30, -16], WORLD, flat).unwrap();
    assert_eq!(seam.in_column([-2, -2]).count(), 2);
    assert_eq!(seam.in_column([-1, -2]).count(), 16);
    assert_eq!(seam.in_column([-1, -1]).count(), 32);
    assert_eq!(seam.in_column([0, -1]).count(), 4);
    assert_eq!(seam.tiles.len(), 60);
}

#[test]
fn town_reservations_force_outward_connections() {
    let gates = |x: i32, z: i32| {
        if (x == 0 && z.abs() <= 1) || (z == 40 && (x - 90).abs() <= 1) || (x > 0 && z < 40) {
            Land(30)
        } else {
            Blocked
        }
    };
    let route = plan_road(7, [90, 30, 40], [0, 30, 0], WORLD, gates).unwrap();
    assert_eq!(route.centerline[1].center.pos, [1, 30, 0]);
    assert_eq!(
        route.centerline[route.centerline.len() - 2].center.pos,
        [90, 30, 39]
    );
    for tile in route.tiles {
        let [x, y, z] = tile.pos;
        assert_eq!(gates(x, z), Land(y));
    }
}

#[test]
fn climbs_with_level_runs_and_limited_cut_and_fill() {
    let height = |x: i32, z: i32| 30 + x.div_euclid(4) + z.signum();
    let route = plan_road(42, [0, 30, 0], [240, 90, 0], WORLD, |x, z| {
        Land(height(x, z))
    })
    .unwrap();
    let mut last = None;
    let mut total = 0;
    for (i, step) in route.centerline.iter().enumerate() {
        if step.rise != 0 {
            assert_eq!(step.rise.abs(), 1);
            if let Some(j) = last {
                assert!(i - j >= 3);
            }
            last = Some(i);
            total += step.rise;
        }
    }
    assert_eq!(total, 60);
    for tile in route.tiles {
        let [x, y, z] = tile.pos;
        assert!(y.abs_diff(height(x, z)) <= EARTHWORK);
    }
}

#[test]
fn straight_level_bridge_with_dry_banks() {
    let river = |x: i32, z: i32| {
        if (-6..6).contains(&x) {
            Water(24)
        } else if z.abs() <= 1 {
            Land(25)
        } else {
            Blocked
        }
    };
    let a = [-20, 25, 0];
    let b = [20, 25, 0];
    let route = plan_road(73, a, b, WORLD, river).unwrap();
    assert_eq!(route, plan_road(73, b, a, WORLD, river).unwrap());
    assert_eq!(route.centerline.len(), 41);
    assert_eq!(route.tiles.iter().filter(|t| t.bridge).count(), 36);
    for (i, s) in route.centerline.iter().enumerate() {
        assert_eq!(s.center.pos, [i as i32 - 20, 25, 0]);
        assert_eq!(s.rise, 0);
        assert_eq!(s.center.bridge, (14..26).contains(&i));
    }
    assert_eq!(route.in_column([-1, -1]).filter(|t| t.bridge).count(), 6);
}

#[test]
fn approaches_a_winding_river_from_higher_ground() {
    let valley = |x: i32, z: i32| {
        let shore = 4 + x.rem_euclid(2);
        if z.abs() < shore {
            Water(24)
        } else {
            Land(24 + (z.abs() - shore).min(48) / 4)
        }
    };
    let route = plan_road(88, [-16, 36, -290], [-16, 36, 320], WORLD, valley).unwrap();
    assert!(route.centerline.iter().any(|s| s.rise < 0));
    assert!(route.centerline.iter().any(|s| s.rise > 0));
    assert!(route.centerline.iter().any(|s| s.center.bridge));
    for tile in route.tiles {
        let [x, y, z] = tile.pos;
        match valley(x, z) {
            Water(h) => assert!(tile.bridge && y > h),
            Land(h) => assert!(y.abs_diff(h) <= EARTHWORK),
            Blocked => unreachable!(),
        }
    }
}

#[test]
fn rejects_wide_water_missing_bank_and_protected_bridge_shoulder() {
    for (at, value) in [
        ([6, 0], Water(24)),
        ([6, 1], Blocked),
        ([0, -1], Blocked),
        ([0, 1], Water(32)),
    ] {
        let result = plan_road(1, [-9, 25, 0], [9, 25, 0], WORLD, |x, z| {
            if [x, z] == at {
                value
            } else if z.abs() > 1 || x.abs() > 9 {
                Blocked
            } else if (-6..6).contains(&x) {
                Water(24)
            } else {
                Land(25)
            }
        });
        assert_eq!(result, Err(RouteError::NoRoute));
    }
}

#[test]
fn detours_around_cliffs_and_protected_shoulders() {
    let obstacle = |x: i32, z: i32| {
        if (-5..=5).contains(&x) && (-4..=4).contains(&z) {
            Land(50)
        } else if z == 1 && x == -14 {
            Blocked
        } else {
            Land(30)
        }
    };
    let route = plan_road(22, [-25, 30, 0], [25, 30, 0], WORLD, obstacle).unwrap();
    assert!(route.centerline.iter().any(|s| s.center.pos[2].abs() >= 6));
    for t in route.tiles {
        assert_eq!(obstacle(t.pos[0], t.pos[2]), Land(30));
    }
}

#[test]
fn rejects_out_of_world_and_never_samples_outside() {
    for p in [
        [i32::MIN, 30, 0],
        [0, 30, 32768],
        [0, 125, 0],
        [1, 0, 0],
        [0, 30, 0],
    ] {
        assert_eq!(
            plan_road(1, [0, 30, 0], p, WORLD, |_, _| unreachable!()),
            Err(RouteError::InvalidEndpoint)
        );
    }
    let checked = |x, z| {
        assert!(WORLD.contains([x, z]));
        Land(30)
    };
    // At a flat boundary the road can move inward first. At the exact
    // corner neither possible starting strip fits.
    let inward = plan_road(1, [-32768, 30, 0], [-32768, 30, 8], WORLD, checked).unwrap();
    assert!(inward.tiles.iter().all(|t| WORLD.contains(xz(t.pos))));
    assert!(inward.centerline.iter().any(|s| s.center.pos[0] > -32768));
    assert_eq!(
        plan_road(
            1,
            [-32768, 30, -32768],
            [-32768, 30, -32760],
            WORLD,
            checked
        ),
        Err(RouteError::NoRoute)
    );
    let edge = plan_road(1, [32758, 30, 32766], [32767, 30, 32766], WORLD, checked).unwrap();
    assert!(edge.tiles.iter().all(|t| WORLD.contains(xz(t.pos))));
    assert_eq!(
        plan_road(1, [0, 30, 0], [1, 30, 1], WORLD, |_, _| Water(24)),
        Err(RouteError::InvalidEndpoint)
    );
}

#[test]
fn fine_pass_recovers_a_narrow_off_grid_dogleg() {
    let path = |x: i32, z: i32| {
        if ((0..=24).contains(&x) && z.abs() <= 1)
            || ((22..=24).contains(&x) && (-1..=19).contains(&z))
            || ((22..=53).contains(&x) && (z - 18).abs() <= 1)
        {
            Land(30)
        } else {
            Blocked
        }
    };
    let a = [0, 30, 0];
    let b = [53, 30, 18];
    let route = plan_road(42, a, b, WORLD, path).unwrap();
    assert_eq!(route, plan_road(42, b, a, WORLD, path).unwrap());
    assert_eq!(route.centerline.len(), 72);
    assert_eq!(route.centerline[23].center.pos, [23, 30, 0]);
    for tile in route.tiles {
        let [x, y, z] = tile.pos;
        assert_eq!(path(x, z), Land(y));
    }
}

#[test]
fn retry_turns_on_negative_z_after_the_coarse_dead_end() {
    // The first turn is eleven steps from the start, off the coarse grid
    // and away from both goal axes. Only the fine pass can take it.
    let start = [-33, 30, -7];
    let goal = [-9, 30, -30];
    let mut samples = Vec::new();
    let route = plan_road(17, goal, start, WORLD, |x, z| {
        samples.push([x, z]);
        if ((-34..=-32).contains(&x) && (-19..=-7).contains(&z))
            || ((-34..=-8).contains(&x) && (-19..=-17).contains(&z))
            || ((-10..=-8).contains(&x) && (-30..=-17).contains(&z))
        {
            Land(30)
        } else {
            Blocked
        }
    })
    .unwrap();
    assert_eq!(route.centerline.len(), 48);
    assert_eq!(route.centerline[11].center.pos, [-33, 30, -18]);
    assert_eq!(route.centerline[35].center.pos, [-9, 30, -18]);
    assert_eq!(samples.len(), samples.iter().collect::<BTreeSet<_>>().len());
    let first_sample = |p| samples.iter().position(|&s| s == p).unwrap();
    assert!(first_sample([-33, -20]) < first_sample([-31, -18]));
}

#[test]
fn blocked_start_strips_fail_before_sampling_the_other_endpoint() {
    let mut samples = Vec::new();
    let result = plan_road(7, [10, 30, 0], [-1, 30, 0], WORLD, |x, z| {
        samples.push([x, z]);
        if [x, z] == [-1, 0] {
            Land(30)
        } else {
            Blocked
        }
    });
    assert_eq!(result, Err(RouteError::NoRoute));
    assert_eq!(samples, [[-1, 0], [-1, 1], [-1, -1], [-2, 0], [0, 0]]);
}

#[test]
fn profile_bands_match_explicit_grade_transitions() {
    // Try every sequence of five small height windows, including
    // sequences forcing successive rises, falls and empty cooldowns.
    let windows = [
        Band(27, 30),
        Band(30, 30),
        Band(31, 31),
        Band(30, 33),
        Band(28, 32),
    ];
    for mut pattern in 0..windows.len().pow(5) {
        let mut states = BTreeSet::from([(30_i32, 0_u8)]);
        let mut grades = Grades::level(Band(30, 30));
        for _ in 0..5 {
            let window = windows[pattern % windows.len()];
            pattern /= windows.len();
            let mut next = BTreeSet::new();
            for (y, wait) in states {
                for h in window.0..=window.1 {
                    if y == h {
                        next.insert((h, wait.saturating_sub(1)));
                    } else if wait == 0 && y.abs_diff(h) == 1 {
                        next.insert((h, 2));
                    }
                }
            }
            grades = grades.advance(window);
            for (band, limit) in [(grades.all, 2), (grades.one, 1), (grades.two, 0)] {
                let explicit = next
                    .iter()
                    .filter(|(_, w)| *w <= limit)
                    .map(|&(h, _)| h)
                    .collect::<BTreeSet<_>>();
                assert_eq!((band.0..=band.1).collect::<BTreeSet<_>>(), explicit);
            }
            states = next;
        }
    }
}

#[test]
fn distance_search_and_sample_budgets() {
    assert_eq!(
        plan_road(5, [0, 30, 0], [865, 30, 0], WORLD, |_, _| unreachable!()),
        Err(RouteError::TooFar)
    );
    let mut calls = 0;
    let result = plan_road(5, [0, 30, 0], [700, 30, 0], WORLD, |x, _| {
        calls += 1;
        if x == 350 {
            Blocked
        } else {
            Land(30)
        }
    });
    assert_eq!(result, Err(RouteError::NodeBudget));
    // Baseline for the shared node limit, including queued coarse nodes.
    // Restarting node IDs or resampling the first pass changes this count.
    assert_eq!(calls, 11_634);
    assert!(calls <= MAX_SAMPLES);
    let mut terrain = Terrain {
        bounds: WORLD,
        sample: flat,
        cache: HashMap::new(),
    };
    for x in 0..MAX_SAMPLES as i32 {
        assert_eq!(terrain.get([x, 0]), Ok(Land(30)));
    }
    assert_eq!(terrain.get([0, 0]), Ok(Land(30)));
    assert_eq!(terrain.get([0, 1]), Err(RouteError::SampleBudget));
}
