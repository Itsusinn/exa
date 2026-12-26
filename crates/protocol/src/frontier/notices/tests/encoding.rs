use super::*;

// Skip the collection encoder on input and the constructor on output.
fn rejected(rows: Vec<Notice>, error: Error) {
    let raw = to_vec(&rows).unwrap();
    assert!(from_slice::<Notices>(&raw).is_err());
    assert_eq!(Notices::new(rows.clone()), Err(error));
    let invalid = Notices { rows };
    assert!(to_vec(&invalid).is_err());
    assert!(to_vec_named(&invalid).is_err());
}

#[test]
fn duplicate_descending_mixed_ticks_and_extra_rows_fail_both_ways() {
    let row = |x, tick| {
        let npc = resident(ValleyAid, x, 0);
        Notice::from_ledger(npc.id, posted(npc, tick)).unwrap()
    };
    let first = row(0, NOW);
    rejected(vec![first, first], Error::NoticeOrder);
    rejected(vec![row(1, NOW), first], Error::NoticeOrder);
    rejected(vec![first, row(1, NOW), row(2, NOW + 1)], Error::Clock);
    rejected(
        (0..=MAX_RESIDENTS as i32).map(|x| row(x, NOW)).collect(),
        Error::TooManyNotices,
    );
}

#[test]
fn illegal_individual_rows_fail_even_inside_an_ordered_array() {
    let npc = resident(RoadCrew, 0, 0);
    let valid = Notice::from_ledger(npc.id, posted(npc, NOW)).unwrap();
    let before = claim(npc, viewer(3, 2))
        .advance(NOW + DELIVERY_TICKS - 1, None)
        .unwrap()
        .after;
    for bad in [
        Notice { serial: 0, ..valid },
        Notice {
            next_supply: NOW,
            ..valid
        },
        Notice {
            tick: NOW + OFFER_TICKS,
            ..valid
        },
        Notice {
            tick: NOW + DELIVERY_TICKS,
            next_supply: NOW + DELIVERY_TICKS + SUPPLY_TICKS,
            ..Notice::from_ledger(npc.id, before).unwrap()
        },
    ] {
        let raw = [(
            bad.id,
            bad.created_at,
            bad.tick,
            bad.serial,
            bad.next_supply,
            bad.state,
        )];
        assert!(from_slice::<Notices>(&to_vec(&raw).unwrap()).is_err());
        assert!(matches!(Notices::new(vec![bad]), Err(Error::Notice(_))));
        assert!(to_vec(&Notices { rows: vec![bad] }).is_err());
    }
}

#[test]
fn array_limits_precede_row_reads_and_truncation_is_rejected() {
    for count in [MAX_RESIDENTS as u32 + 1, u32::MAX] {
        let mut header = vec![0xdd];
        header.extend(count.to_be_bytes());
        let error = from_slice::<Notices>(&header).unwrap_err();
        assert!(
            error
                .to_string()
                .contains(&format!("at most {MAX_RESIDENTS} public rows")),
            "{error}"
        );
    }
    let npc = resident(RoadCrew, 0, 0);
    let one = project(&[(npc, posted(npc, NOW))]);
    let bytes = to_vec(&one).unwrap();
    assert_eq!(bytes[0], 0x91);
    for end in 0..bytes.len() {
        assert!(
            from_slice::<Notices>(&bytes[..end]).is_err(),
            "prefix {end}"
        );
    }
    for invalid in [
        vec![0xc0],
        vec![0xdc, 0, MAX_RESIDENTS as u8],
        to_vec(&(one,)).unwrap(),
    ] {
        assert!(from_slice::<Notices>(&invalid).is_err());
    }
}

#[test]
fn full_neighborhood_and_temporary_tuples_with_and_without_a_private_page() {
    // Count-saturated sample with wide integer fields. No vehicles, actors,
    // world envelope, transport headers, or other world payloads.
    let me = viewer(7, u32::MAX);
    let tick = clock(NOW + (1_u64 << 40) * SUPPLY_TICKS).elapsed_ticks();
    let mut entries = Vec::new();
    for faction in Faction::ALL {
        for x in -VIEW_RADIUS..=VIEW_RADIUS {
            for z in -VIEW_RADIUS..=VIEW_RADIUS {
                let npc = resident(faction, x, z);
                let offer = posted(npc, NOW).advance(tick, None).unwrap().after;
                let taken = offer.accept(tick, offer.fields().serial, me.owner).unwrap();
                entries.push((npc, taken));
            }
        }
    }
    assert_eq!(entries.len(), 98);
    assert_eq!(entries.len(), MAX_RESIDENTS);
    let public = scene(&entries.iter().map(|(npc, _)| *npc).collect::<Vec<_>>());
    let notices = roundtrip(&project(&entries));
    for row in notices.rows() {
        assert_eq!(notices.get(row.id), Some(row));
        assert!(row.serial > u64::from(u32::MAX));
    }
    for id in [0, resident(ValleyAid, 4, 0).id, u32::MAX] {
        assert!(notices.get(id).is_none());
    }

    let page = entries
        .iter()
        .take(TRACKING_PAGE_SIZE)
        .map(|&(npc, ledger)| hint(npc, ledger, me))
        .collect();
    let mut private = snapshot(17, me, tick, page);
    private.tracking.next_after = Some(private.tracking.rows.last().unwrap().id);
    private.tracking.total = entries.len() as u32;
    let &(npc, ledger) = entries
        .iter()
        .find(|(npc, _)| npc.position == CENTER)
        .unwrap();
    private.selection = Some(panel(npc, ledger, me));

    let items = exa_item_catalog::registry().unwrap();
    let size = to_vec(&notices).unwrap().len();
    let scene_size = to_vec(&public).unwrap().len();
    assert!(size <= 3 + MAX_RESIDENTS * 80);
    for view in [None, Some(&private)] {
        let bytes = to_vec(&(&public, &notices, view)).unwrap();
        let private_size = to_vec(&view).unwrap().len();
        assert_eq!(bytes.len(), 1 + scene_size + size + private_size);
        let (scene, rows, decoded): (PublicScene, Notices, Option<PrivateSnapshot>) =
            from_slice(&bytes).unwrap();
        assert_eq!(scene, public);
        assert_eq!(rows, notices);
        assert_eq!(decoded.as_ref(), view);
        scene.validate_for(CENTER, &[]).unwrap();
        if let Some(snapshot) = &decoded {
            snapshot
                .validate_for(17, u32::MAX, tick, &scene, items)
                .unwrap();
        }
        rows.validate_for(&scene, CENTER, tick, decoded.as_ref())
            .unwrap();
        println!("98 residents, 0 vehicles | Notices={size} PublicScene={scene_size} Option<PrivateSnapshot>={private_size} private={} tuple={} bytes", view.is_some(), bytes.len());
    }
}
