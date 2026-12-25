use super::*;

#[test]
fn public_bytes_ignore_identity_and_generation_but_private_views_must_agree() {
    let me = actor(7, 3);
    for (id, faction) in BOTH {
        let npc = resident(id, faction);
        let posted = fresh(faction, 0);
        let claim = posted.accept(0, 1, me.owner).unwrap();
        let row = project(id, claim);
        let mine = panel(id, claim, me);
        let hint = Tracking::from_ledger(id, FEET, claim, me.owner).unwrap();
        row.validate_for(&npc, 0, None, None).unwrap();
        row.validate_for(&npc, 0, Some(&mine), None).unwrap();
        row.validate_for(&npc, 0, None, Some(&hint)).unwrap();
        row.validate_for(&npc, 0, Some(&mine), Some(&hint)).unwrap();
        for other in [actor(8, 3), actor(7, 4)] {
            let theirs = posted.accept(0, 1, other.owner).unwrap();
            let public = project(id, theirs);
            assert_eq!(to_vec(&row).unwrap(), to_vec(&public).unwrap());
            let view = panel(id, theirs, me);
            assert_ne!(view, mine);
            public.validate_for(&npc, 0, Some(&view), None).unwrap();
            assert!(public
                .validate_for(&npc, 0, Some(&view), Some(&hint))
                .is_err());
            assert!(Tracking::from_ledger(id, FEET, theirs, me.owner).is_err());
        }
        assert_eq!(
            row.validate_for(
                &npc,
                0,
                Some(&mine),
                Some(&Tracking {
                    generation: 4,
                    ..hint
                })
            ),
            Err(Error::Generation)
        );
        assert!(project(id, posted)
            .validate_for(&npc, 0, None, Some(&hint))
            .is_err());
        assert!(row
            .validate_for(&npc, 0, Some(&panel(id, posted, me)), None)
            .is_err());
    }
}

#[test]
fn panel_preview_can_age_but_cannot_hide_changes() {
    let me = actor(5, 9);
    let npc = resident(AID, Faction::ValleyAid);
    let initial = fresh(Faction::ValleyAid, 0);
    let view = panel(AID, initial, me);
    let later = initial.advance(1, None).unwrap().after;
    project(AID, later)
        .validate_for(&npc, 1, Some(&view), None)
        .unwrap();
    assert!(project(AID, initial)
        .validate_for(&npc, 0, Some(&panel(AID, later, me)), None)
        .is_err());
    let claim = initial.accept(0, 1, me.owner).unwrap();
    let old = panel(AID, claim, me);
    let current = claim.advance(SUPPLY_TICKS, None).unwrap().after;
    let row = project(AID, current);
    assert_eq!(row.state, project(AID, claim).state);
    assert!(row
        .validate_for(&npc, SUPPLY_TICKS, Some(&old), None)
        .is_err());
    row.validate_for(&npc, SUPPLY_TICKS, Some(&panel(AID, current, me)), None)
        .unwrap();
    let other = panel(CREW, fresh(Faction::RoadCrew, 0), me);
    assert!(project(AID, initial)
        .validate_for(&npc, 0, Some(&other), None)
        .is_err());
}

#[test]
fn same_frame_rejects_wrong_clock_resident_and_tracking_even_if_valid_alone() {
    let me = actor(5, 9);
    let npc = resident(AID, Faction::ValleyAid);
    let now = SUPPLY_TICKS + 3;
    let posted = fresh(Faction::ValleyAid, 0)
        .advance(now, None)
        .unwrap()
        .after;
    let claim = posted.accept(now, 2, me.owner).unwrap();
    let row = project(AID, claim);
    let hint = Tracking::from_ledger(AID, FEET, claim, me.owner).unwrap();
    row.validate_for(&npc, now, None, Some(&hint)).unwrap();
    let view = panel(AID, claim, me);
    for mismatch in [
        Notice { serial: 3, ..row },
        Notice {
            state: Claimed {
                quantity: 1,
                deadline: hint.deadline,
            },
            ..row
        },
        Notice {
            state: Claimed {
                quantity: 2,
                deadline: hint.deadline - 1,
            },
            ..row
        },
    ] {
        mismatch.validate_for(&npc, now, None, None).unwrap();
        assert!(mismatch.validate_for(&npc, now, Some(&view), None).is_err());
    }
    assert!(row.validate_for(&npc, now - 1, None, None).is_err());
    for wrong in [
        resident(CREW, Faction::RoadCrew),
        Resident {
            faction: Faction::RoadCrew as u8,
            ..npc
        },
        Resident {
            yaw: f32::NAN,
            ..npc
        },
        Resident {
            position: [-1., 24., 3.],
            ..npc
        },
    ] {
        assert!(row.validate_for(&wrong, now, None, None).is_err());
    }
    for wrong in [
        Tracking {
            id: CREW,
            faction: Faction::RoadCrew as u8,
            ..hint
        },
        Tracking {
            position: [2., 24., 3.5],
            ..hint
        },
        Tracking {
            tick: now + 1,
            ..hint
        },
        Tracking { serial: 1, ..hint },
        Tracking {
            quantity: 1,
            ..hint
        },
        Tracking {
            deadline: hint.deadline - 1,
            ..hint
        },
    ] {
        wrong.validate().unwrap();
        assert!(row.validate_for(&npc, now, None, Some(&wrong)).is_err());
    }
    assert!(row
        .validate_for(
            &npc,
            now,
            None,
            Some(&Tracking {
                generation: 0,
                ..hint
            })
        )
        .is_err());
}

#[test]
fn projection_checks_faction_and_first_opening_even_after_acceptance() {
    let owner = actor(2, 1).owner;
    for (id, faction) in BOTH {
        let start = fresh(faction, 0);
        assert_eq!(
            Notice::from_ledger(id ^ 0x0100_0000, start),
            Err(Error::Resident)
        );
        assert_eq!(
            Notice::from_ledger(0x8100_0001, start),
            Err(Error::Resident)
        );
        let empty = Stock::from_fields(faction as u8, Default::default()).unwrap();
        let unfunded = Relief::new(empty, 0).unwrap();
        assert_eq!(Notice::from_ledger(id, unfunded), Err(Error::Serial));
        // A3 permits a late first opening for arbitrary initial stocks.
        // C1b funded the first issue at creation for every resident.
        let mut fields = fresh(faction, 1).accept(1, 1, owner).unwrap().fields();
        fields.created_at = 0;
        let shifted = Relief::restore(fields, 1, Some(owner)).unwrap();
        assert_eq!(Notice::from_ledger(id, shifted), Err(Error::Time));
    }
}
