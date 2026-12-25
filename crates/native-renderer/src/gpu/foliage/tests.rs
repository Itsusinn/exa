use super::*;
use exa_native_client::terrain::{Groups, Network, Ticket};
use selection::Selection;

mod hardware;

fn ticket(n: u64) -> Ticket {
    Ticket::Near {
        network: Network {
            session: 7,
            epoch: 11,
        },
        origin: [0; 3],
        serial: n,
    }
}

fn settle(s: &mut Selection) {
    while s.pending() > 0 {
        let n = s.upload(|_, slot, points| {
            assert!(slot < BATCHES as u32);
            assert!((1..=PER_BATCH).contains(&points.len()));
        });
        assert!((1..=6).contains(&n));
    }
    let slots: std::collections::BTreeSet<_> = s.live.values().map(|b| b.slot).collect();
    assert_eq!(slots.len(), s.live.len());
}

#[test]
fn r7_assets_have_distinct_finite_geometry_and_root_weights() {
    let mut mesh = mesh::Mesh::default();
    for (i, (name, kind, bend)) in ASSETS.into_iter().enumerate() {
        assert_eq!(Kind::parse(name), Some(kind));
        assert_eq!(i, kind as usize);
        let range = mesh.append(kind);
        assert_eq!(
            range.len(),
            [20, 24, 24, 24, 25, 36, 12, 10, 16, 20, 15][i] * 3
        );
        let mut flex = 0f32;
        for v in &mesh.0[range.start as usize..range.end as usize] {
            assert!(
                v.iter().all(|x| x.is_finite()),
                "Nonfinite vertex in {name}"
            );
            assert!(Vec3::from_slice(v).length() < 0.8);
            assert!((Vec3::from_slice(&v[3..]).length() - 1.).abs() < 1e-5);
            assert!((0.0..=1.0).contains(&v[9]));
            flex = flex.max(v[9]);
        }
        assert_eq!(flex > 0., bend > 0.);
        let row = instance([-30.5, 2., -2.25], kind);
        assert_eq!(row[3].abs(), bend);
        assert_eq!(row[3] < 0., i < 3);
        assert!((0.79999..=1.20001).contains(&row[4].hypot(row[5])));
    }
}

#[test]
fn anchor_updates_supersede_pending_work_and_never_inherit_old_instances() {
    let old = vec![("grass", vec![[0., 0., 0.]])];
    let next = vec![("grass", vec![[1., 0., 0.]])];
    let mut s = Selection::default();
    let sources = |n, v| std::iter::once((ticket(n), v, &old));
    s.select(sources(1, 0), Vec3::ZERO, true);
    settle(&mut s);
    s.select(sources(1, 0), Vec3::X * 0.49, true);
    assert_eq!(s.upload(|_, _, _| panic!("Static view uploaded twice")), 0);
    s.select(std::iter::once((ticket(1), 1, &next)), Vec3::ZERO, true);
    assert!(s.live.is_empty());
    s.select(sources(2, 0), Vec3::ZERO, true);
    assert_eq!(s.pending(), 1);
    settle(&mut s);
    assert_eq!(s.live[&(ticket(2), 0, Grass)].points, old[0].1);
    s.select(std::iter::empty(), Vec3::ZERO, true);
    assert!(s.live.is_empty() && s.pending() == 0);
}

#[test]
fn v4_defers_only_radial_replacement_and_cancels_an_immediate_return() {
    let anchors = vec![("pine", vec![[0., 2., 0.], [10., 2., 0.]])];
    let src = || std::iter::once((ticket(8), 0, &anchors));
    let eye = Vec3::new(-37., 2., 0.);
    let mut s = Selection::default();
    s.select(src(), eye, true);
    settle(&mut s);
    let both = |s: &Selection| s.live[&(ticket(8), 0, Pine)].points.len() == 2;
    assert!(both(&s));
    s.select(src(), eye - Vec3::X, true);
    assert!(both(&s) && s.pending() == 1);
    s.select(src(), eye, true);
    assert!(both(&s) && s.pending() == 0);
    s.select(src(), eye - Vec3::X, false);
    assert!(s.live.is_empty() && s.pending() == 1);
    settle(&mut s);
    assert_eq!(s.live[&(ticket(8), 0, Pine)].points, vec![anchors[0].1[0]]);
    s.select(src(), eye - Vec3::X * 11., true);
    assert!(s.live.is_empty() && s.pending() == 0);
}

#[test]
fn pressure_bounds_batches_points_attempts_and_slot_reuse() {
    for (points, limit) in [(300, 64), (1, 512)] {
        let a: Groups = vec![("rush", vec![[2.; 3]; points])];
        let mut s = Selection::default();
        s.select((0..513).rev().map(|n| (ticket(n), 0, &a)), Vec3::ZERO, true);
        assert!(s.capped);
        assert_eq!(s.pending(), limit);
        settle(&mut s);
        assert_eq!(s.live.len(), limit);
        assert_eq!(
            s.live.values().map(|b| b.points.len()).sum::<usize>(),
            limit * points.min(256)
        );
        s.select((1..514).map(|n| (ticket(n), 0, &a)), Vec3::ZERO, true);
        assert_eq!(s.pending(), 1);
        settle(&mut s);
        assert!(s.live.keys().all(|k| k.0 != ticket(0)));
    }
}
