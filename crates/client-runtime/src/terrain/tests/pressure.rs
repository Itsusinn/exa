use super::*;
use exa_terrain_display::coverage::MAX_NODES;

fn fine(x: i32, z: i32) -> Tile {
    Tile {
        origin: [16 * x, 16 * z],
        stride: 1,
    }
}

#[test]
fn full_cache_defers_fine_and_retries_after_coarse_commit() {
    let (mut t, mut s) = fixture([0, 0]);
    // Prefill Display with real overlapping views and empty tickets. Exclude placeholders from live and mesh measurements.
    let mut epoch = 1;
    for x in (64..128).step_by(8) {
        for z in (64..88).step_by(8) {
            epoch += 1;
            let network = Network {
                session: s.generation,
                epoch,
            };
            let version = Version {
                revision: 1,
                mesh_revision: epoch,
            };
            let keys: Vec<_> = (x..x + 8)
                .flat_map(|i| (z..z + 8).map(move |j| fine(i, j)))
                .collect();
            let snapshot = Snapshot {
                network,
                center: [x + 4, z + 4],
                world_ready: true,
                raw: keys.iter().map(|&k| (k, version)).collect(),
                ..Default::default()
            };
            let _ = t.display.sync(snapshot, 0).unwrap();
            let tickets: Vec<_> = keys
                .into_iter()
                .map(|tile| Ticket::Far {
                    network,
                    tile,
                    version,
                })
                .collect();
            for &ticket in &tickets {
                t.display.stage(ticket, 0).unwrap();
            }
            assert_eq!(t.display.complete(tickets, 0).installed.len(), 64);
        }
    }
    assert!(s.model.distant.view(epoch + 1, [24, 24]));
    let first = fine(24, 24);
    let other = fine(25, 24);
    let coarse = Tile {
        origin: [1024, 1024],
        stride: 16,
    };
    // Occupy the single Mesher slot with the second fine result before receiving the coarse layer that frees capacity.
    for k in [first, other] {
        tile(&mut s.model, k, 1, STONE);
    }
    wait(
        &mut t,
        &mut s,
        |_, _| unreachable!(),
        |f| !f.scene.staged.is_empty(),
    );
    assert_eq!(t.display.cut().far.len(), MAX_NODES);
    assert_eq!(t.display.reclaimable().count(), 0);
    tile(&mut s.model, coarse, 1, STONE);
    wait(
        &mut t,
        &mut s,
        |ticket, _| {
            assert!(matches!(ticket, Ticket::Far { tile, .. } if tile == coarse));
            false
        },
        |f| f.attempts == 1,
    );
    assert_eq!(t.display.far().len(), MAX_NODES);
    let f = t.update(&mut s, |_, _| true).unwrap();
    assert_eq!(f.changes.released.len(), 256);
    assert!(f.scene.display.cut().far.contains(&coarse));
    drain(&mut t, &mut s);
    assert!(t.display.cut().far.contains(&first));
    assert!(t.display.cut().far.contains(&other));
    assert!(t.staged.is_empty());
}

#[test]
fn device_rebuild_drops_deferred_data_and_reuploads_before_selection() {
    let (mut t, mut s) = fixture([-1, 0]);
    let key = fine(-1, 0);
    tile(&mut s.model, key, 1, STONE);
    column(&mut s.model, -1, 0);
    drain(&mut t, &mut s);
    tile(&mut s.model, key, 2, AIR);
    wait(&mut t, &mut s, |_, _| false, |f| f.attempts == 1);
    assert_eq!(t.display.far()[&key].vertices, 36);
    t.device_lost();
    let f = t.update(&mut s, |_, _| false).unwrap();
    assert_eq!(f.visible().count(), 0);
    assert_eq!(f.near_current(), 0);
    assert_eq!(f.coverage().unwrap().uploaded, 0);
    let mut fresh = BTreeSet::new();
    wait(
        &mut t,
        &mut s,
        |ticket, data| {
            assert_eq!(data.vertices(), 0);
            assert!(fresh.insert(ticket));
            true
        },
        |f| f.work == Work::default(),
    );
    assert_eq!(fresh.len(), 9);
    assert!(t.display.visible().all(|r| fresh.contains(&r.ticket)));
    assert_eq!(t.display.far()[&key].vertices, 0);
}
