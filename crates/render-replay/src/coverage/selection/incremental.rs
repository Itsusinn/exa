//! Compare local decisions with a full traversal using the same pre-transition visibility.
use super::*;

fn compare(d: &mut Display, update: impl FnOnce(&mut Display) -> Changes) -> Changes {
    let before = d.cut.clone();
    let residents = d.far.clone();
    let changes = update(d);
    let observed = std::mem::replace(&mut d.cut, before);
    let reference = d.build_cut(None);
    assert_eq!(observed, reference);
    for (key, r) in &d.far {
        let age = residents
            .get(key)
            .filter(|old| {
                old.ticket == r.ticket && d.cut.far.contains(key) == reference.far.contains(key)
            })
            .map_or(d.now, |old| old.since_ms);
        assert_eq!(r.since_ms, age, "Selection age changed for {key:?}");
    }
    d.cut = observed;
    changes
}

fn sync(d: &mut Display, s: &Snapshot) -> Changes {
    compare(d, |d| d.sync(s.clone(), d.now + 1).unwrap())
}

fn publish(d: &mut Display, tickets: &[Ticket]) {
    for &t in tickets {
        d.stage(t, 0).unwrap();
    }
    let changes = compare(d, |d| d.complete(tickets.iter().copied(), d.now + 1));
    assert_eq!(changes.installed, tickets);
}

fn far(s: &Snapshot, tile: Tile) -> Ticket {
    Ticket::Far {
        network: s.network,
        tile,
        version: s.raw[&tile],
    }
}

#[test]
fn incremental_matches_full_on_cross_root_edits_swaps_and_reversal() {
    let mut d = Display::default();
    let mut s = Snapshot {
        network: Network {
            session: 1,
            epoch: 1,
        },
        world_ready: true,
        ..Default::default()
    };
    let mut stamp = 1_u64 << 33;
    let mut revision = || {
        stamp += 1;
        Version {
            revision: stamp + 10,
            mesh_revision: stamp,
        }
    };
    let columns = [[-16, -16], [-16, 0], [0, -16], [0, 0]];
    let keys = columns.map(|origin| Tile { origin, stride: 1 });
    for key in keys {
        s.raw.insert(key, revision());
        s.sections
            .extend((0..8).map(|i| [key.origin[0], i * 16, key.origin[1]]));
    }
    let _ = sync(&mut d, &s);
    publish(&mut d, &keys.map(|k| far(&s, k)));
    for i in 0..8 {
        let tickets = columns.map(|[x, z]| d.targets[&[x, i * 16, z]]);
        for batch in tickets.chunks(2) {
            publish(&mut d, batch);
        }
        assert_eq!(d.cut.far.len(), if i == 7 { 0 } else { 4 });
        assert_eq!(d.cut.covered_columns, 4);
    }

    // Drop an inactive, known-stale tile from the raw cache, then unload its
    // empty top section. A same-size swap must not resurrect old coverage.
    let obsolete = keys[0];
    let old = s.raw.insert(obsolete, revision()).unwrap();
    let _ = sync(&mut d, &s);
    let watermark = s.raw.remove(&obsolete).unwrap();
    let fringe = Tile {
        origin: [64, 0],
        stride: 1,
    };
    s.raw.insert(fringe, revision());
    let missing = [-16, 112, -16];
    s.sections.remove(&missing);
    s.sections.insert([16, 0, 0]);
    let _ = sync(&mut d, &s);
    assert_eq!(d.known[&obsolete], watermark);
    assert_eq!(d.cut.covered_columns, 3);
    assert_eq!(d.cut.near.len(), 31);
    s.raw.insert(obsolete, old);
    let _ = sync(&mut d, &s);
    assert_eq!(d.stage(far(&s, obsolete), 0), Err(StageError::Stale));
    s.raw.insert(obsolete, watermark);
    s.dirty.insert([0; 3]);
    let _ = sync(&mut d, &s);
    let edit = d.targets[&[0; 3]];
    publish(&mut d, &[far(&s, obsolete), edit, far(&s, fringe)]);
    assert_eq!(d.cut.covered_columns, 5);
    assert_eq!(d.cut.near.len(), 24);
    s.dirty.clear();
    for x in [-5, 0, 5, 0] {
        s.center[0] = x;
        s.network.epoch += 1;
        let _ = sync(&mut d, &s);
        let pending: Vec<_> = d.pending_near().map(|(_, ticket)| ticket).collect();
        for batch in pending.chunks(3) {
            publish(&mut d, batch);
        }
    }
    assert_eq!(d.cut.far, BTreeSet::from([obsolete, fringe]));
}

#[test]
fn split_parents_switch_on_fourth_child_in_independent_roots() {
    let mut d = Display::default();
    let mut s = Snapshot {
        network: Network {
            session: 1,
            epoch: 1,
        },
        world_ready: true,
        ..Default::default()
    };
    let parents = [[-1024, -1024], [512, 0]].map(|origin| Tile { origin, stride: 32 });
    let children = parents.map(|key| key.children().unwrap());
    for key in parents.into_iter().chain(children.into_iter().flatten()) {
        s.raw.insert(
            key,
            Version {
                revision: 1,
                mesh_revision: 1,
            },
        );
    }
    let _ = sync(&mut d, &s);
    publish(&mut d, &parents.map(|k| far(&s, k)));
    for i in 0..4 {
        for (index, group) in children.iter().enumerate() {
            publish(&mut d, &[far(&s, group[i])]);
            assert_eq!(d.cut.far.contains(&parents[index]), i < 3);
            assert_eq!(d.cut.complete_roots.len(), 2);
            assert_eq!(d.cut.covered_columns, 2048);
        }
    }
    assert_eq!(d.cut.far.len(), 8);
}
