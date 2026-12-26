use exa_protocol::distant_plan;
use exa_terrain_display::{coverage::*, Coverage};
use std::collections::BTreeSet;

fn snapshot(center: [i32; 2], epoch: u64) -> Snapshot {
    Snapshot {
        network: Network { session: 1, epoch },
        center,
        world_ready: true,
        ..Snapshot::default()
    }
}

fn version(mesh_revision: u64) -> Version {
    Version {
        revision: mesh_revision + 10,
        mesh_revision,
    }
}

fn tile(x: i32, z: i32, stride: u8) -> Tile {
    Tile {
        origin: [x, z],
        stride,
    }
}

fn far(s: &Snapshot, tile: Tile) -> Ticket {
    Ticket::Far {
        network: s.network,
        tile,
        version: s.raw[&tile],
    }
}

fn column([x, z]: [i32; 2]) -> impl Iterator<Item = Section> {
    (0..8).map(move |y| [x * 16, y * 16, z * 16])
}

fn sync(d: &mut Display, s: &Snapshot) -> Changes {
    d.sync(s.clone(), 0).unwrap()
}

fn publish(d: &mut Display, tickets: impl IntoIterator<Item = Ticket>, size: usize) -> Changes {
    let tickets: Vec<_> = tickets.into_iter().collect();
    for &t in &tickets {
        d.stage(t, size).unwrap();
    }
    let changes = d.complete(tickets.clone(), 0);
    assert_eq!(changes.installed, tickets);
    changes
}

fn report(d: &Display) -> Report {
    d.report(Work::default())
}

#[test]
fn r6_forest_exact_cut_and_checkpoint() {
    let mut d = Display::default();
    assert_eq!(report(&d).level, None);
    let mut s = snapshot([-12, 0], 2);
    let plan = distant_plan(s.center);
    let roots: BTreeSet<_> = (-5..=3)
        .flat_map(|x| (-4..=4).map(move |z| tile(x * 512, z * 512, 32)))
        .collect();
    let targets: BTreeSet<_> = plan.nodes.iter().copied().collect();
    s.raw = plan
        .nodes
        .iter()
        .enumerate()
        .map(|(i, &k)| (k, version(1 + i as u64)))
        .collect();
    let near: BTreeSet<_> = (-15..=-9)
        .flat_map(|x| (-3..=3).map(move |z| [x, z]))
        .collect();
    s.sections = near.iter().copied().flat_map(column).collect();
    let _ = sync(&mut d, &s);
    assert_eq!(
        (d.roots().len(), d.wanted().len(), s.sections.len()),
        (81, 581, 392)
    );
    assert_eq!(d.roots(), &roots);
    assert_eq!(d.wanted(), &targets);
    let r = report(&d);
    assert_eq!(
        (r.received, r.uploaded, r.covered_columns, r.level),
        (581, 0, 0, None)
    );

    let sections: Vec<_> = d.near_targets().values().copied().collect();
    for t in sections.iter().copied().rev() {
        d.stage(t, 0).unwrap();
    }
    for &k in plan.nodes.iter().rev() {
        d.stage(far(&s, k), 6).unwrap();
    }
    assert_eq!(report(&d).staged, 973);
    assert_eq!(report(&d).level, None);
    assert_eq!(d.uploads(392).tickets, sections);
    assert_eq!(d.complete(sections, 1).installed.len(), 392);
    assert_eq!(report(&d).level, Some(Coverage::Near));

    // Withhold a hidden ancestor. The area is complete but the plan is not.
    let hidden = tile(-512, 0, 32);
    let all_but_one: Vec<_> = targets
        .iter()
        .filter(|&&k| k != hidden)
        .map(|&k| far(&s, k))
        .collect();
    assert_eq!(d.complete(all_but_one, 2).installed.len(), 580);
    let r = report(&d);
    assert_eq!(
        (r.level, r.guard_current, r.uploaded, r.outdated),
        (Some(Coverage::Guard), 81, 580, 1)
    );
    assert_eq!((r.columns_total, r.covered_columns), (81 * 1024, 81 * 1024));
    assert_eq!(d.cut().complete_roots, roots);
    assert_eq!(d.complete([far(&s, hidden)], 3).installed.len(), 1);
    let r = report(&d);
    assert_eq!(
        (r.level, r.received, r.uploaded, r.outdated, r.staged),
        (Some(Coverage::Full), 581, 581, 0, 0)
    );
    assert_eq!(d.far().keys().copied().collect::<BTreeSet<_>>(), targets);
    assert_eq!(d.cut().near, s.sections);
    let near_tiles: BTreeSet<_> = near.iter().map(|[x, z]| tile(x * 16, z * 16, 1)).collect();
    assert_eq!(d.cut().near_columns, near_tiles);
    assert_eq!(d.cut().far, &plan.leaves - &near_tiles);
    assert_eq!(d.cut().far.len() + 49, plan.leaves.len());
    let expected: Vec<_> = s
        .sections
        .iter()
        .map(|o| d.near()[o].ticket)
        .chain(d.cut().far.iter().map(|k| far(&s, *k)))
        .collect();
    assert_eq!(d.visible().map(|r| r.ticket).collect::<Vec<_>>(), expected);
    for work in [
        Work {
            in_flight: 1,
            ..Work::default()
        },
        Work {
            ready: 1,
            ..Work::default()
        },
        Work {
            far_pending: 1,
            ..Work::default()
        },
    ] {
        assert_eq!(d.report(work).level, Some(Coverage::Guard));
    }
    assert_eq!(
        d.report(Work {
            near_pending: 1,
            ..Work::default()
        })
        .level,
        None
    );

    s.raw.remove(&hidden);
    let _ = sync(&mut d, &s);
    assert_eq!(report(&d).level, Some(Coverage::Guard));
    s.world_ready = false;
    let _ = sync(&mut d, &s);
    assert_eq!(report(&d).level, None);
    let released = d.close().released;
    assert_eq!(released.len(), 973);
    assert!(d.far().is_empty() && d.near().is_empty() && d.watermarks().is_empty());
    assert_eq!(d.cut(), &Cut::default());
}

#[test]
fn streamed_forest_publishes_each_ticket_once_without_losing_area() {
    let mut d = Display::default();
    let mut s = snapshot([-12, 0], 1);
    let plan = distant_plan(s.center);
    s.sections = (-15..=-9)
        .flat_map(|x| (-3..=3).flat_map(move |z| column([x, z])))
        .collect();
    let _ = sync(&mut d, &s);
    let mut near: Vec<_> = d.near_targets().values().copied().collect();
    let mut area = 0;
    let mut sync_time = std::time::Duration::ZERO;
    let mut upload_time = std::time::Duration::ZERO;
    for (index, &k) in plan.nodes.iter().enumerate() {
        s.raw.insert(k, version((1 << 33) + index as u64));
        let input = s.clone();
        let start = std::time::Instant::now();
        let change = d.sync(input, index as u64).unwrap();
        sync_time += start.elapsed();
        assert!(change.released.is_empty() && change.cancelled.is_empty());
        let far = far(&s, k);
        d.stage(far, 6).unwrap();
        let local = near.pop();
        if let Some(ticket) = local {
            d.stage(ticket, 0).unwrap();
        }
        let start = std::time::Instant::now();
        let installed = d.complete(local.into_iter().chain([far]), index as u64);
        upload_time += start.elapsed();
        assert_eq!(installed.installed.len(), 1 + usize::from(local.is_some()));
        assert!(installed.released.is_empty());
        assert!(d.cut().covered_columns >= area);
        area = d.cut().covered_columns;
    }
    assert!(near.is_empty());
    assert_eq!((d.near().len(), d.far().len()), (392, 581));
    assert_eq!(area, 82944);
    assert_eq!(d.cut().far, &plan.leaves - &d.cut().near_columns);
    assert_eq!(report(&d).level, Some(Coverage::Full));
    eprintln!("Forest sync {sync_time:?}, publish {upload_time:?}");
}

#[test]
fn negative_guard_air_edits_and_same_size_unload() {
    let mut d = Display::default();
    let mut s = snapshot([-1, -1], 1);
    let fine = tile(-16, -16, 1);
    let forbidden = tile(-32, -32, 2);
    let other = tile(1024, 1024, 32);
    for k in [fine, forbidden, other] {
        s.raw.insert(k, version(1));
    }
    s.sections.extend(column([-1, -1]));
    let _ = sync(&mut d, &s);
    let _ = publish(&mut d, [fine, forbidden, other].map(|k| far(&s, k)), 0);
    assert_eq!(d.cut().far, BTreeSet::from([fine, other]));
    assert_eq!(d.cut().complete_roots, BTreeSet::from([other]));
    assert_eq!(d.cut().covered_columns, 1025);
    let mut sections: Vec<_> = d.near_targets().values().copied().collect();
    let last = sections.pop().unwrap();
    let _ = publish(&mut d, sections, 0);
    let first = [-16, 0, -16];
    let old = d.near_targets()[&first];
    s.dirty.insert(first);
    let _ = sync(&mut d, &s);
    let edit = d.near_targets()[&first];
    assert_ne!(edit, old);
    assert_eq!(d.stage(old, 3), Err(StageError::Stale));
    assert_eq!(publish(&mut d, [edit], 3).released, BTreeSet::from([old]));
    assert!(d.cut().near.is_empty());
    assert!(d.cut().far.contains(&fine));
    let _ = publish(&mut d, [last], 0);
    assert_eq!(d.cut().near, s.sections);
    assert_eq!(d.cut().far, BTreeSet::from([other]));
    assert_eq!(d.cut().covered_columns, 1025);

    let top = [-16, 112, -16];
    s.dirty.clear();
    s.sections.remove(&top);
    s.sections.insert([0; 3]);
    assert_eq!(sync(&mut d, &s).released, BTreeSet::from([last]));
    assert!(d.cut().near.is_empty() && d.cut().far.contains(&fine));
    s.sections.remove(&[0; 3]);
    s.sections.insert(top);
    let _ = sync(&mut d, &s);
    let new = d.near_targets()[&top];
    assert_ne!(new, last);
    let _ = publish(&mut d, [new], 0);
    s.raw.insert(fine, version(2));
    s.sections.remove(&top);
    let _ = sync(&mut d, &s);
    assert_eq!(d.cut().near, s.sections);
    assert_eq!(d.cut().far, BTreeSet::from([other]));
    assert_eq!(d.cut().covered_columns, 1024);
    assert_eq!(publish(&mut d, [far(&s, fine)], 0).released.len(), 1);
    assert!(d.cut().near.is_empty() && d.cut().far.contains(&fine));
}

#[test]
fn parent_and_partial_children_256_arrival_sets() {
    let parent = tile(512, 0, 32);
    let children = parent.children().unwrap();
    let mut s = snapshot([0, 0], 1);
    s.raw.insert(parent, version(1));
    for k in children {
        s.raw.insert(k, version(1));
    }
    let mut seed = 726411u32;
    for i in 0..256 {
        let mut d = Display::default();
        let _ = sync(&mut d, &s);
        seed = seed.wrapping_mul(1664525).wrapping_add(1013904223);
        let mut order = children;
        order.rotate_left(i % 4);
        let mut arrived = BTreeSet::new();
        for (j, k) in [parent].into_iter().chain(order).enumerate() {
            if (seed >> (j + 20)) & 1 == 0 {
                continue;
            }
            arrived.insert(k);
            let _ = publish(&mut d, [far(&s, k)], 0);
            let mut expected = arrived.clone();
            if expected.len() == 5 {
                expected.remove(&parent);
            } else if expected.contains(&parent) {
                expected = BTreeSet::from([parent]);
            }
            assert_eq!(d.cut().far, expected);
            let area = if expected.contains(&parent) {
                1024
            } else {
                expected.len() * 256
            };
            assert_eq!(d.cut().covered_columns, area);
            assert_eq!(d.cut().complete_roots.contains(&parent), area == 1024);
        }
    }
}

#[test]
fn watermarks_outlive_raw_eviction_but_not_reconnect() {
    let mut d = Display::default();
    let mut s = snapshot([0, 0], 1);
    let parent = tile(512, 0, 32);
    let unknown = tile(-1024, 1024, 32);
    let stamp = 1_u64 << 40;
    for k in [parent, unknown]
        .into_iter()
        .chain(parent.children().unwrap())
    {
        s.raw.insert(k, version(stamp));
    }
    let _ = sync(&mut d, &s);
    let _ = publish(&mut d, [far(&s, parent), far(&s, unknown)], 12);
    s.raw.insert(parent, version(stamp + 1));
    s.raw.remove(&unknown);
    let _ = sync(&mut d, &s);
    assert_eq!(d.cut().far, BTreeSet::from([parent, unknown]));
    let _ = publish(&mut d, parent.children().unwrap().map(|k| far(&s, k)), 6);
    let expected = d.cut().far.clone();
    assert!(!expected.contains(&parent));
    s.network.epoch += 1;
    s.center = [-64, 0]; // Parent now wanted as a leaf.
    assert!(distant_plan(s.center).leaves.contains(&parent));
    s.raw.clear();
    let _ = sync(&mut d, &s);
    assert_eq!(d.watermarks()[&parent], version(stamp + 1));
    assert_eq!(d.cut().far, expected);
    s.raw.insert(parent, version(stamp));
    let _ = sync(&mut d, &s);
    assert_eq!(d.stage(far(&s, parent), 0), Err(StageError::Stale));
    s.raw.insert(parent, version(stamp + 2));
    let _ = sync(&mut d, &s);
    let _ = publish(&mut d, [far(&s, parent)], 0);
    s.raw.insert(parent, version(stamp + 1));
    let _ = sync(&mut d, &s);
    assert_eq!(d.cut().far, BTreeSet::from([parent, unknown]));
    assert_eq!(d.watermarks()[&parent], version(stamp + 2));
    s.network = Network {
        session: 2,
        epoch: 1,
    };
    s.raw.insert(parent, version(1));
    assert_eq!(sync(&mut d, &s).released.len(), 6);
    assert_eq!(d.watermarks(), &s.raw);
    let _ = publish(&mut d, [far(&s, parent)], 0);
    assert_eq!(d.cut().far, BTreeSet::from([parent]));
}

#[test]
fn obsolete_jobs_cannot_publish_across_edits_a_b_a_or_repeated_sessions() {
    let mut d = Display::default();
    let mut s = snapshot([-12, 0], 2);
    let k = tile(-192, 0, 1);
    let origin = [-192, 0, 0];
    s.sections.insert(origin);
    s.raw.insert(k, version(1));
    let _ = sync(&mut d, &s);
    let obsolete = [d.near_targets()[&origin], far(&s, k)];
    for t in obsolete {
        d.stage(t, 3).unwrap();
    }
    s.dirty.insert(origin);
    s.raw.insert(k, version(2));
    assert_eq!(sync(&mut d, &s).cancelled, BTreeSet::from(obsolete));
    s.dirty.clear();
    let next = [d.near_targets()[&origin], far(&s, k)];
    let wrong_source = Ticket::Far {
        network: s.network,
        tile: k,
        version: Version {
            revision: 1,
            mesh_revision: 2,
        },
    };
    assert_eq!(d.stage(wrong_source, 3), Err(StageError::Stale));
    let _ = publish(&mut d, next, 3);
    let before = d.cut().clone();
    assert!(d.complete(obsolete, 1).installed.is_empty());
    assert_eq!(d.cut(), &before);
    let a = s.clone();
    s = snapshot([500, 500], 3);
    assert_eq!(sync(&mut d, &s).released, BTreeSet::from(next));
    assert!(d.sync(a.clone(), 2).is_err());
    assert!(d.watermarks().is_empty());
    s = a;
    s.network.epoch = 4;
    let _ = sync(&mut d, &s);
    for t in obsolete.into_iter().chain(next) {
        assert_eq!(d.stage(t, 0), Err(StageError::Stale));
    }
    let mut previous = [d.near_targets()[&origin], far(&s, k)];
    for session in 2..=5 {
        for t in previous {
            d.stage(t, 0).unwrap();
        }
        s.network = Network { session, epoch: 1 };
        s.raw.insert(k, version(1));
        assert_eq!(sync(&mut d, &s).cancelled, BTreeSet::from(previous));
        assert!(d.complete(previous, 1).installed.is_empty());
        for t in previous {
            assert_eq!(d.stage(t, 3), Err(StageError::Stale));
        }
        previous = [d.near_targets()[&origin], far(&s, k)];
    }
    let _ = publish(&mut d, previous, 6);
    assert_eq!(d.close().released, BTreeSet::from(previous));
    assert!(d.sync(s, 0).is_err());
    assert!(d.complete(previous, 1).installed.is_empty());
}

#[test]
fn fallback_capacity_priority_and_exact_deadline() {
    let mut d = Display::default();
    let mut s = snapshot([0, 0], 1);
    // Oldest column sorts last. One of its sections is air.
    s.sections.extend(column([3, 3]));
    let _ = sync(&mut d, &s);
    let mut first: Vec<_> = d.near_targets().values().copied().collect();
    let air = first.pop().unwrap();
    let _ = publish(&mut d, [air], 0);
    let _ = publish(&mut d, first, 3);
    s.sections = (0..12).flat_map(|i| column([i % 4, i / 4])).collect();
    assert_eq!(
        d.sync(s.clone(), 10).unwrap().released,
        BTreeSet::from([air])
    );
    let second: Vec<_> = d.near_targets().values().copied().collect();
    let _ = publish(&mut d, second, 3);
    s.sections.clear();
    let coarse = tile(0, 0, 2);
    s.raw.insert(coarse, version(1));
    let delta = d.sync(s.clone(), 20).unwrap();
    assert_eq!(delta.unloaded.len(), 96);
    assert_eq!(delta.released.len(), 7);
    assert!(delta.released.is_subset(&delta.unloaded));
    assert_eq!(d.visible().copied().collect::<Vec<_>>(), d.fallback());
    let _ = publish(&mut d, [far(&s, coarse)], 6);
    assert_eq!(d.fallback().len(), 96);
    assert_eq!(d.fallback_priority()[0], [48, 48]);
    assert_eq!(d.fallback_priority().len(), 13);
    s.sections.insert([0; 3]);
    let _ = sync(&mut d, &s);
    let replacement = d.near_targets()[&[0; 3]];
    assert_eq!(publish(&mut d, [replacement], 3).released.len(), 1);
    assert_eq!(d.fallback().len(), 95);
    s.sections.clear();
    assert!(sync(&mut d, &s).released.is_empty());
    assert_eq!(d.fallback().len(), 96);
    assert_eq!(d.fallback().last().unwrap().ticket, replacement);
    assert_eq!(report(&d).fallback_vertices, 288);
    assert_eq!(d.cut().covered_columns, 0);
    assert!(d.complete([], 3010).released.is_empty());
    assert!(d.complete([], 5).released.is_empty());
    assert_eq!(d.complete([], 3011).released.len(), 7);
    assert_eq!(report(&d).expired, 7);
    // The now permitted ancestor retires exactly its four columns.
    s.network.epoch += 1;
    s.center = [-8, -8];
    assert_eq!(d.sync(s, 3020).unwrap().released.len(), 32);
    assert_eq!(d.cut().far, BTreeSet::from([coarse]));
    assert_eq!(report(&d).fallback_vertices, (96 - 7 - 32) * 3);
    assert_eq!(d.complete([], 3021).released.len(), 57);
    assert_eq!(report(&d).expired, 64);
    assert!(d.fallback().is_empty());
}

#[test]
fn fallback_vertex_limit_and_same_origin_replacement() {
    let mut d = Display::default();
    let mut s = snapshot([0, 0], 1);
    s.sections.extend([[0; 3], [16, 0, 0]]);
    let _ = sync(&mut d, &s);
    let a = d.near_targets()[&[0; 3]];
    let b = d.near_targets()[&[16, 0, 0]];
    let _ = publish(&mut d, [a], MAX_FALLBACK_VERTICES);
    let _ = publish(&mut d, [b], 3);
    s.sections.clear();
    assert_eq!(sync(&mut d, &s).released, BTreeSet::from([b]));
    assert_eq!(report(&d).fallback_vertices, 300000);
    s.sections.insert([0; 3]);
    let _ = sync(&mut d, &s);
    let back = d.near_targets()[&[0; 3]];
    assert_ne!(a, back);
    assert_eq!(publish(&mut d, [back], 9).released, BTreeSet::from([a]));
    assert!(d.fallback().is_empty());
    s.sections.clear();
    let k = tile(0, 0, 1);
    s.raw.insert(k, version(3));
    let _ = sync(&mut d, &s);
    assert_eq!(report(&d).fallback_vertices, 9);
    assert_eq!(
        publish(&mut d, [far(&s, k)], 0).released,
        BTreeSet::from([back])
    );
    assert_eq!(report(&d).fallback_vertices, 0);
}

fn filled_display(count: usize) -> (Display, Snapshot) {
    let mut d = Display::default();
    let mut epoch = 0;
    // Only production plans: walk 24 overlapping views and upload 8x8
    // distinct fine tiles per visit. The old cuts span two retained roots.
    for x in (64..128).step_by(8) {
        for z in (64..88).step_by(8) {
            epoch += 1;
            let mut s = snapshot([x + 4, z + 4], epoch);
            for i in x..x + 8 {
                for j in z..z + 8 {
                    if s.raw.len() + d.far().len() < count {
                        s.raw.insert(tile(i * 16, j * 16, 1), version(epoch));
                    }
                }
            }
            let _ = sync(&mut d, &s);
            let _ = publish(&mut d, s.raw.keys().map(|&k| far(&s, k)), MAX_FINE_VERTICES);
        }
    }
    let mut s = snapshot([24, 24], epoch + 1);
    let coarse = tile(1024, 1024, 16);
    assert!(distant_plan(s.center).leaves.contains(&coarse));
    for k in [coarse, tile(384, 384, 1)] {
        s.raw.insert(k, version(99));
    }
    let _ = sync(&mut d, &s);
    assert_eq!(d.cut().far.len(), count);
    assert_eq!(d.cut().covered_columns, count);
    (d, s)
}

#[test]
fn full_cache_defers_fine_then_replaces_256_and_retries() {
    let (mut d, mut s) = filled_display(MAX_NODES);
    // One child still has raw data when its displayed mesh is evicted.
    let retained = tile(1024, 1024, 1);
    s.raw.insert(retained, d.watermarks()[&retained]);
    let _ = sync(&mut d, &s);
    assert_eq!(d.reclaimable().count(), 0);
    let coarse = tile(1024, 1024, 16);
    let fine = tile(384, 384, 1);
    let f = far(&s, fine);
    let c = far(&s, coarse);
    assert_eq!(report(&d).vertices, MAX_VERTICES);
    let old = d.cut().clone();
    assert_eq!(
        d.stage(f, MAX_FINE_VERTICES + 1),
        Err(StageError::OverBudget)
    );
    d.stage(f, MAX_FINE_VERTICES).unwrap();
    assert_eq!(d.stage(f, 1), Err(StageError::Duplicate));
    let decision = d.uploads(1);
    assert!(decision.tickets.is_empty());
    assert_eq!(decision.prioritize, Some(coarse));
    assert!(d.complete([f], 1).installed.is_empty());
    assert_eq!(
        d.stage(c, MAX_COARSE_VERTICES + 1),
        Err(StageError::OverBudget)
    );
    assert_eq!(&old, d.cut());
    assert_eq!(d.ready()[&f], MAX_FINE_VERTICES);
    let retired: BTreeSet<_> = d
        .far()
        .iter()
        .filter(|(k, _)| coarse.contains_column(k.origin.map(|v| v / 16)))
        .map(|(_, r)| r.ticket)
        .collect();
    assert_eq!(retired.len(), 256);
    d.stage(c, MAX_COARSE_VERTICES).unwrap();
    assert_eq!(d.uploads(2).tickets, [c]);
    assert_eq!(&old, d.cut());
    let swap = d.complete([c], 2);
    assert_eq!(swap.installed, [c]);
    assert_eq!(swap.released, retired);
    for ticket in &retired {
        let Ticket::Far { tile, .. } = ticket else {
            unreachable!()
        };
        assert_eq!(d.watermarks().get(tile), s.raw.get(tile));
    }
    s.raw.remove(&retained);
    let _ = sync(&mut d, &s);
    assert!(!d.watermarks().contains_key(&retained));
    assert_eq!(d.far().len(), 1281);
    assert_eq!(d.cut().covered_columns, 1536);
    assert!(d.cut().far.contains(&coarse));
    assert_eq!(d.uploads(1).tickets, [f]);
    assert_eq!(d.complete([f], 3).installed, [f]);
    assert_eq!(d.cut().covered_columns, 1537);
    assert_eq!(
        report(&d).vertices,
        1281 * MAX_FINE_VERTICES + MAX_COARSE_VERTICES
    );
    assert!(d.ready().is_empty());
}

#[test]
fn inactive_eviction_preserves_selection_and_resident_replacement_at_capacity() {
    let (mut d, mut s) = filled_display(MAX_NODES - 1);
    let coarse = tile(1024, 1024, 16);
    let fine = tile(384, 384, 1);
    let _ = publish(&mut d, [far(&s, coarse)], 6);
    assert_eq!(d.far().len(), MAX_NODES);
    assert_eq!(d.reclaimable().count(), 256);
    let before = d.cut().clone();
    s.raw.insert(coarse, version(100));
    let _ = sync(&mut d, &s);
    assert_eq!(publish(&mut d, [far(&s, coarse)], 12).released.len(), 1);
    assert_eq!(d.cut(), &before);
    let first = tile(1024, 1024, 1);
    let victim = d.far()[&first].ticket;
    let delta = publish(&mut d, [far(&s, fine)], 6);
    assert_eq!(delta.released, BTreeSet::from([victim]));
    assert!(!d.far().contains_key(&first) && !d.watermarks().contains_key(&first));
    assert_eq!(d.far().len(), MAX_NODES);
    assert_eq!(d.cut().covered_columns, before.covered_columns + 1);
    assert_eq!(&d.cut().far - &BTreeSet::from([fine]), before.far);
    let selected = d.cut().clone();
    let _ = sync(&mut d, &s);
    assert_eq!(d.cut(), &selected);
}

#[test]
fn staged_cpu_result_survives_motion_but_old_callback_does_not() {
    let mut d = Display::default();
    let mut s = snapshot([0, 0], 2);
    let k = tile(0, 0, 1);
    s.raw.insert(k, version(1));
    s.sections.extend(column([0, 0]));
    let _ = sync(&mut d, &s);
    let first = far(&s, k);
    d.stage(first, 42).unwrap();
    let old = d.pending_near().next().unwrap().1;
    d.stage(old, 0).unwrap();
    s.center = [1, 0];
    s.network.epoch = 3;
    let moved = sync(&mut d, &s);
    let current = far(&s, k);
    assert_eq!(moved.retagged[&first], current);
    assert_eq!(moved.cancelled, BTreeSet::from([old]));
    assert_eq!(d.pending_near().count(), 8);
    assert!(d.complete([first, old], 1).installed.is_empty());
    assert_eq!(d.uploads(2).tickets, [current]);
    assert_eq!(d.complete([current], 2).installed, [current]);
    assert_eq!(d.far()[&k].vertices, 42);
    let mut pending: Vec<_> = d.pending_near().map(|(_, t)| t).collect();
    let top = pending.pop().unwrap();
    let _ = publish(&mut d, pending, 6);
    s.dirty.insert([0; 3]);
    let _ = sync(&mut d, &s);
    let _ = publish(&mut d, [top], 0);
    assert!(d.cut().near.is_empty() && d.cut().far.contains(&k));
    let edited = d.pending_near().next().unwrap().1;
    let _ = publish(&mut d, [edited], 6);
    assert_eq!(d.cut().near, s.sections);
    assert!(d.cut().far.is_empty());
}

#[test]
fn raw_updates_preserve_pending_near_work_and_same_size_swaps_cancel_only_removed_keys() {
    let mut d = Display::default();
    let mut s = snapshot([-1, 0], 1);
    let left = [-16, 0, 0];
    let right = [0, 0, 0];
    let remote = tile(-32, 0, 1);
    s.sections.extend([left, right]);
    s.raw.insert(remote, version(1));
    let _ = sync(&mut d, &s);
    let kept = d.near_targets()[&left];
    let replaced = d.near_targets()[&right];
    let old_far = far(&s, remote);
    for t in [kept, replaced, old_far] {
        d.stage(t, 6).unwrap();
    }

    s.raw.insert(remote, version(2));
    let changed = sync(&mut d, &s);
    assert_eq!(changed.cancelled, BTreeSet::from([old_far]));
    assert_eq!(d.uploads(3).tickets, [kept, replaced]);
    let fresh = far(&s, remote);
    d.stage(fresh, 12).unwrap();
    s.sections.remove(&right);
    let added = [0, 16, 0];
    s.sections.insert(added);
    let changed = sync(&mut d, &s);
    assert_eq!(changed.cancelled, BTreeSet::from([replaced]));
    assert_eq!(
        d.pending_near().collect::<Vec<_>>(),
        [(added, d.near_targets()[&added])]
    );
    assert_eq!(
        d.complete([replaced, old_far, kept, fresh], 2).installed,
        [kept, fresh]
    );
    assert_eq!(d.far()[&remote].vertices, 12);
    assert_eq!(d.near()[&left].ticket, kept);
}

#[test]
fn invalid_replacement_session_preserves_staged_jobs_and_fallback_deadline() {
    let mut d = Display::default();
    let mut s = snapshot([0, 0], 1);
    let remote = tile(16, 0, 1);
    s.raw.insert(remote, version(1));
    s.sections.insert([0; 3]);
    let _ = sync(&mut d, &s);
    let first = d.near_targets()[&[0; 3]];
    let _ = publish(&mut d, [first], 12);
    s.sections.clear();
    let _ = d.sync(s.clone(), 2).unwrap();
    let pending = far(&s, remote);
    d.stage(pending, 24).unwrap();

    // A malformed future view must not close the current session, expire
    // previous terrain, or consume the next session number.
    let mut bad = snapshot([0, 0], 1);
    bad.network.session += 1;
    bad.raw.insert(tile(1, 0, 1), version(7));
    bad.sections.insert([0, -16, 0]);
    assert_eq!(
        d.sync(bad.clone(), u64::MAX).unwrap_err(),
        "invalid near grid"
    );
    bad.sections.clear();
    assert_eq!(d.sync(bad, u64::MAX).unwrap_err(), "invalid raw cache");
    assert_eq!(d.fallback()[0].ticket, first);
    assert_eq!(d.ready()[&pending], 24);
    let accepted = d.complete([pending], 2 + FALLBACK_MS);
    assert_eq!(accepted.installed, [pending]);
    assert!(accepted.released.is_empty());
    assert_eq!(
        d.complete([], 3 + FALLBACK_MS).released,
        BTreeSet::from([first])
    );
    assert_eq!(report(&d).expired, 1);
    s.network.session += 1;
    assert_eq!(sync(&mut d, &s).released, BTreeSet::from([pending]));
}

#[test]
fn clipped_world_corner_and_rejected_snapshots() {
    let mut d = Display::default();
    let mut s = snapshot([-2048, 2047], 1);
    s.sections = (-2048..=-2045)
        .flat_map(|x| (2044..=2047).flat_map(move |z| column([x, z])))
        .collect();
    let plan = distant_plan(s.center);
    s.raw = plan.nodes.iter().map(|&k| (k, version(1))).collect();
    let _ = sync(&mut d, &s);
    let ready: Vec<_> = d
        .pending_near()
        .map(|(_, t)| t)
        .chain(s.raw.keys().map(|&k| far(&s, k)))
        .collect();
    let _ = publish(&mut d, ready, 0);
    let r = report(&d);
    assert_eq!(
        (r.near_current, r.guard_current, r.roots_covered, r.level),
        (128, 25, 25, Some(Coverage::Full))
    );
    let before = d.cut().clone();
    let mut malformed = s.clone();
    malformed.raw.insert(tile(1, 0, 2), version(1));
    assert!(d.sync(malformed, 1).is_err());
    let mut malformed = s.clone();
    malformed.sections.insert([0, 128, 0]);
    assert!(d.sync(malformed, 2).is_err());
    let mut malformed = s.clone();
    malformed.raw = (0..=1536)
        .map(|i| (tile(i * 16, 0, 1), version(1)))
        .collect();
    assert!(d.sync(malformed, 3).is_err());
    s.center = [0, 0];
    assert!(d.sync(s, 4).is_err());
    assert_eq!(&before, d.cut());
    assert_eq!(report(&d), r);
}
