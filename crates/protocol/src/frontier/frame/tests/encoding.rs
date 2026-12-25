use super::*;

// Bypass only the outer serializer. Each nested value must be valid alone.
fn raw(f: &FrontierSnapshot) -> Vec<u8> {
    to_vec(&(f.tick, f.clock, &f.scene, &f.notices, &f.private)).unwrap()
}

fn reject(f: &FrontierSnapshot) {
    assert!(to_vec(f).is_err());
    assert!(from_slice::<FrontierSnapshot>(&raw(f)).is_err());
}

#[test]
fn compact_array_preserves_independent_time_limits_even_when_empty() {
    let items = catalog();
    let mut w = world(ALICE);
    w.survival = None;
    let max = i64::MAX as u64;
    let mut f = empty();
    for (tick, elapsed) in [(0, 0), (0, max), (max, 0), (max, max)] {
        f.tick = tick;
        f.clock = clock(elapsed);
        f.validate_for(Sandbox, ALICE, &w, &items).unwrap();
        let bytes = to_vec(&f).unwrap();
        assert_eq!(bytes[0], 0x95);
        assert_eq!(bytes, raw(&f));
        assert_eq!(from_slice::<FrontierSnapshot>(&bytes).unwrap(), f);
    }
    for bad in [max + 1, u64::MAX] {
        f.tick = bad;
        f.clock = clock(0);
        assert_eq!(f.validate_for(Sandbox, ALICE, &w, &items), Err(Error::Tick));
        reject(&f);
        f.tick = 0;
        f.clock = clock(bad);
        assert_eq!(
            f.validate_for(Sandbox, ALICE, &w, &items),
            Err(Error::Clock)
        );
        reject(&f);
    }
}

#[test]
fn both_directions_reject_unpaired_residents_notices_and_wrong_clocks() {
    let mut f = frame(ALICE);
    f.private = None;
    f.clock = clock(NOW - 1);
    reject(&f);
    f.clock = clock(NOW);
    f.scene = PublicScene::default();
    reject(&f);
    let mut other = resident();
    other.id += 1;
    other.position[2] += 16.;
    f.scene = PublicScene::new(vec![], vec![other]).unwrap();
    reject(&f);
    f.notices = empty().notices;
    reject(&f);

    let mut private_only = frame(ALICE);
    private_only.scene = PublicScene::default();
    private_only.notices = empty().notices;
    private_only.clock = clock(NOW + 1);
    reject(&private_only);
}

#[test]
fn both_directions_reject_stale_visible_targets() {
    let mut f = frame(BOB);
    cargo(&mut f).target.revision -= 1;
    reject(&f);
    cargo(&mut f).target = TARGET;
    f.scene = PublicScene::new(vec![car(Some(ALICE))], vec![resident()]).unwrap();
    reject(&f);
    f.scene = PublicScene::new(vec![car(None)], vec![resident()]).unwrap();
    cargo(&mut f).slots = None;
    reject(&f);

    let mut f = frame(ALICE);
    let mut moved = resident();
    moved.position[0] += 0.25;
    f.scene = PublicScene::new(vec![], vec![moved]).unwrap();
    reject(&f);
    f.scene = PublicScene::new(vec![], vec![resident()]).unwrap();
    let posted = Relief::new(Stock::new(Faction::ValleyAid), NOW).unwrap();
    f.notices = Notices::new(vec![Notice::from_ledger(resident().id, posted).unwrap()]).unwrap();
    reject(&f);
    assert!(matches!(
        f.validate_for(Survival, ALICE, &world(ALICE), &catalog()),
        Err(Error::Notices(notices::Error::Notice(_)))
    ));
}

#[test]
fn panel_must_agree_with_the_public_ledger_even_without_local_tracking() {
    use crate::community::{Panel, PanelKey};
    let mut f = frame(BOB);
    let key = PanelKey {
        id: resident().id,
        token: 7,
        revision: 2,
    };
    let posted = Relief::new(Stock::new(Faction::ValleyAid), NOW).unwrap();
    let select = |ledger| {
        Some(Selection::Resident(
            Panel::from_ledger(key, ledger, viewer(BOB)).unwrap(),
        ))
    };
    f.private.as_mut().unwrap().selection = select(posted);
    reject(&f);
    let claimed = posted.accept(NOW, 1, viewer(ALICE).owner).unwrap();
    f.private.as_mut().unwrap().selection = select(claimed);
    let decoded: FrontierSnapshot = from_slice(&to_vec(&f).unwrap()).unwrap();
    decoded
        .validate_for(Survival, BOB, &world(BOB), &catalog())
        .unwrap();
    f.scene = PublicScene::default();
    f.notices = empty().notices;
    reject(&f);
}

#[test]
fn truncated_frames_and_oversized_nested_headers_fail_closed() {
    for f in [empty(), frame(ALICE), frame(BOB)] {
        let bytes = to_vec(&f).unwrap();
        assert_eq!(bytes, raw(&f));
        for end in 0..bytes.len() {
            assert!(
                from_slice::<FrontierSnapshot>(&bytes[..end]).is_err(),
                "end={end}"
            );
        }
    }
    for prefix in [
        &[0x95, 0, 0, 0x92][..],
        &[0x95, 0, 0, 0x92, 0x90],
        &[0x95, 0, 0, 0x92, 0x90, 0x90],
    ] {
        let mut bytes = prefix.to_vec();
        bytes.push(0xdd);
        bytes.extend(u32::MAX.to_be_bytes());
        let err = from_slice::<FrontierSnapshot>(&bytes).unwrap_err();
        assert!(err.to_string().contains("public rows"), "{err}");
    }
}

// Keep the selected parked car and seat one player in a second car.
// At yaw zero VehiclePose::driver_feet adds 0.30 m above the anchor.
fn bob_with_driver(driver: u32) -> (Snapshot3d, FrontierSnapshot) {
    let mut w = world(BOB);
    let mut f = frame(BOB);
    let mut occupied = car(Some(driver));
    occupied.target.id += 1;
    occupied.anchor = [3., 26., 5.];
    let [x, y, z] = occupied.anchor;
    let seated = w.actors.iter_mut().find(|a| a.id == driver).unwrap();
    seated.position = [x, y + 0.30, z];
    if driver == BOB {
        w.body.position = seated.position;
    }
    f.scene = PublicScene::new(vec![car(None), occupied], vec![resident()]).unwrap();
    (w, f)
}

fn bob_panel() -> Selection {
    use crate::community::{Panel, PanelKey};
    let key = PanelKey {
        id: resident().id,
        token: 7,
        revision: 2,
    };
    let claimed = Relief::new(Stock::new(Faction::ValleyAid), NOW)
        .unwrap()
        .accept(NOW, 1, viewer(ALICE).owner)
        .unwrap();
    Selection::Resident(Panel::from_ledger(key, claimed, viewer(BOB)).unwrap())
}

fn reject_driver_selection(w: &Snapshot3d, f: &FrontierSnapshot) {
    let items = catalog();
    let view = f.private.as_deref().unwrap();
    f.scene.validate_for(w.body.position, &w.actors).unwrap();
    view.validate().unwrap();
    f.notices
        .validate_for(&f.scene, w.body.position, NOW, Some(view))
        .unwrap();
    assert_eq!(
        view.validate_for(BOB, LIFE, NOW, &f.scene, &items),
        Err(private::Error::Driving)
    );
    assert_eq!(
        f.validate_for(Survival, BOB, w, &items),
        Err(Error::Private(private::Error::Driving))
    );

    // Run both directions before asserting. raw encodes all nested values
    // independently and bypasses only the outer frame's checks.
    let bytes = raw(f);
    let encode = to_vec(f);
    let decode = from_slice::<FrontierSnapshot>(&bytes);
    let rejected = (encode.is_err(), decode.is_err());
    eprintln!(
        "driver selection rejected: encode={} decode={}",
        rejected.0, rejected.1
    );
    assert_eq!(rejected, (true, true), "(encode rejected, decode rejected)");
}

#[test]
fn driver_cannot_select_another_parked_cargo_box() {
    let (w, f) = bob_with_driver(BOB);
    reject_driver_selection(&w, &f);
}

#[test]
fn driver_cannot_select_a_visible_resident_panel() {
    let (w, mut f) = bob_with_driver(BOB);
    f.private.as_mut().unwrap().selection = Some(bob_panel());
    reject_driver_selection(&w, &f);
}

fn check_bob_roundtrip(w: &Snapshot3d, f: &FrontierSnapshot) {
    let items = catalog();
    f.validate_for(Survival, BOB, w, &items).unwrap();
    let bytes = to_vec(f).unwrap();
    assert_eq!(bytes, raw(f));
    let decoded: FrontierSnapshot = from_slice(&bytes).unwrap();
    assert_eq!(&decoded, f);
    decoded.validate_for(Survival, BOB, w, &items).unwrap();
}

#[test]
fn another_driver_does_not_interrupt_either_selection() {
    let (w, mut f) = bob_with_driver(ALICE);
    check_bob_roundtrip(&w, &f);
    f.private.as_mut().unwrap().selection = Some(bob_panel());
    check_bob_roundtrip(&w, &f);
}

#[test]
fn driver_without_selection_keeps_tracking_and_old_replies() {
    let (w, mut f) = bob_with_driver(BOB);
    let npc = resident();
    let bob = viewer(BOB).owner;
    let claimed = Relief::new(Stock::new(Faction::ValleyAid), NOW)
        .unwrap()
        .accept(NOW, 1, bob)
        .unwrap();
    let notice = Notice::from_ledger(npc.id, claimed).unwrap();
    assert_eq!(f.notices.get(npc.id), Some(&notice));
    let view = f.private.as_mut().unwrap();
    view.selection = None;
    view.tracking.total = 1;
    view.tracking
        .rows
        .push(Tracking::from_ledger(npc.id, npc.position, claimed, bob).unwrap());
    assert!(view.receipt.is_some() && view.vehicle_result.is_some());
    check_bob_roundtrip(&w, &f);
}
