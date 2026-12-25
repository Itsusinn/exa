use super::*;
use crate::ItemRegistry;

// Exercise the independent private envelope check with a valid login table.
// No inventory, cargo or server assets participate in the notice projection.
pub(super) fn catalog() -> ItemRegistry {
    use crate::{
        inventory_block, EquipmentKind, ItemDefinition, ItemKind, UseEffect, AIR, BANDAGE, BERRIES,
        BLOCK_IDS, CROWBAR, DRINK, FIELD_SUPPLIES, ITEM_STACK_LIMIT, RATION, WATER,
    };
    use exa_model::vehicle::VehiclePart;

    let item = |id: &str, kind| ItemDefinition {
        id: id.into(),
        name: id.into(),
        kind,
        legacy_name: None,
        stack_limit: ITEM_STACK_LIMIT,
        mass_g: None,
        volume_ml: None,
        durability_max: None,
        effect: None,
    };
    let mut items = vec![
        item(FIELD_SUPPLIES, ItemKind::Supply),
        item(BANDAGE, ItemKind::Supply),
        ItemDefinition {
            stack_limit: 1,
            durability_max: Some(60),
            ..item(CROWBAR, ItemKind::Tool)
        },
    ];
    for (index, key) in BLOCK_IDS.into_iter().enumerate() {
        let block = index as u8;
        if !matches!(block, AIR | WATER) && inventory_block(block) == block {
            items.push(item(
                &key.replace("game:", "exa:"),
                ItemKind::Block(key.into()),
            ));
        }
    }
    for kind in EquipmentKind::ALL {
        items.push(item(kind.item_id(), ItemKind::Equipment(kind)));
    }
    for part in VehiclePart::ALL {
        items.push(item(part.item_id(), ItemKind::Supply));
    }
    for id in [RATION, BERRIES, DRINK] {
        items.push(ItemDefinition {
            effect: Some(if id == DRINK {
                UseEffect::Water(1)
            } else {
                UseEffect::Food(1)
            }),
            ..item(id, ItemKind::Supply)
        });
    }
    ItemRegistry::try_from(items).unwrap()
}

#[test]
fn same_public_bytes_for_two_recipients_with_different_panels_and_pages() {
    let a = resident(ValleyAid, 0, 0);
    let b = resident(RoadCrew, 0, 0);
    let alice = viewer(7, 3);
    let bob = viewer(8, 4);
    let first = claim(a, alice);
    let second = claim(b, bob);
    let scene = scene(&[a, b]);
    let now = clock(NOW).elapsed_ticks();
    let items = catalog();
    let encode = |id, me: Standing, tracked| {
        let mut view = snapshot(id, me, now, vec![tracked]);
        view.selection = Some(panel(a, first, me));
        let bytes = to_vec(&view).unwrap();
        let decoded: PrivateSnapshot = from_slice(&bytes).unwrap();
        decoded
            .validate_for(id, me.owner.generation(), now, &scene, &items)
            .unwrap();
        let notices = project(&[(a, first), (b, second)]);
        notices
            .validate_for(&scene, CENTER, now, Some(&decoded))
            .unwrap();
        (to_vec(&notices).unwrap(), bytes)
    };
    let (left, mine) = encode(17, alice, hint(a, first, alice));
    let (right, other) = encode(18, bob, hint(b, second, bob));
    assert_ne!(mine, other);
    assert_eq!(left, right);
    // Changing only the claimants also leaves the public representation intact.
    let swapped = project(&[(a, claim(a, bob)), (b, claim(b, alice))]);
    assert_eq!(to_vec(&swapped).unwrap(), left);
    let spectator = snapshot(19, viewer(9, 1), now, vec![]);
    spectator.validate_for(19, 1, now, &scene, &items).unwrap();
    swapped
        .validate_for(&scene, CENTER, now, Some(&spectator))
        .unwrap();
}

#[test]
fn local_claim_without_panel_is_checked_between_distant_rows() {
    let me = viewer(3, 2);
    let far = resident(ValleyAid, -10, 0);
    let near = resident(ValleyAid, 0, 0);
    let other = resident(RoadCrew, 0, 0);
    let last = resident(RoadCrew, 10, 0);
    let local = claim(near, me);
    let current = hint(near, local, me);
    let rows = vec![
        hint(far, claim(far, me), me),
        current,
        hint(last, claim(last, me), me),
    ];
    let mut view = snapshot(4, me, NOW, rows);
    let public = scene(&[near, other]);
    let notices = project(&[(near, local), (other, posted(other, NOW))]);
    let items = catalog();
    view.validate_for(4, 2, NOW, &public, &items).unwrap();
    notices
        .validate_for(&public, CENTER, NOW, Some(&view))
        .unwrap();
    let unclaimed = project(&[(near, posted(near, NOW)), (other, posted(other, NOW))]);
    assert_eq!(
        unclaimed.validate_for(&public, CENTER, NOW, Some(&view)),
        Err(Error::Notice(community::Error::Ledger))
    );
    let only_remote = snapshot(4, me, NOW, vec![hint(far, claim(far, me), me)]);
    project(&[])
        .validate_for(&scene(&[]), CENTER, NOW, Some(&only_remote))
        .unwrap();

    for wrong in [
        Tracking {
            quantity: 1,
            ..current
        },
        Tracking {
            serial: 2,
            ..current
        },
        Tracking {
            deadline: current.deadline - 1,
            ..current
        },
    ] {
        view.tracking.rows[1] = wrong;
        view.validate_for(4, 2, NOW, &public, &items).unwrap();
        assert_eq!(
            notices.validate_for(&public, CENTER, NOW, Some(&view)),
            Err(Error::Notice(community::Error::Ledger))
        );
    }
    view.tracking.rows[1] = current;
    view.tracking.rows[1].position[0] += 0.5;
    view.validate().unwrap();
    assert_eq!(
        notices.validate_for(&public, CENTER, NOW, Some(&view)),
        Err(Error::Notice(community::Error::Resident))
    );
    view.tracking.rows[1] = current;
    view.selection = Some(panel(far, claim(far, me), me));
    view.validate().unwrap();
    assert_eq!(
        notices.validate_for(&public, CENTER, NOW, Some(&view)),
        Err(Error::ResidentMismatch)
    );
}

#[test]
fn off_page_panel_must_match_its_notice_and_respect_page_coverage() {
    let me = viewer(1, 5);
    let first = resident(ValleyAid, 0, 0);
    let last = resident(RoadCrew, 0, 0);
    let public = scene(&[first, last]);
    let notices = project(&[(first, claim(first, me)), (last, claim(last, me))]);
    let rows: Vec<_> = (0..TRACKING_PAGE_SIZE as i32)
        .map(|z| {
            let far = resident(ValleyAid, 10, z);
            hint(far, claim(far, me), me)
        })
        .collect();
    let mut view = snapshot(1, me, NOW, rows);
    view.tracking.request_id = 1;
    view.tracking.after = Some(first.id);
    view.tracking.total += 2;
    view.tracking.next_after = Some(view.tracking.rows.last().unwrap().id);
    let items = catalog();
    for npc in [first, last] {
        view.selection = Some(panel(npc, claim(npc, me), me));
        view.validate_for(1, 5, NOW, &public, &items).unwrap();
        notices
            .validate_for(&public, CENTER, NOW, Some(&view))
            .unwrap();
        view.selection = Some(panel(npc, posted(npc, NOW), me));
        view.validate_for(1, 5, NOW, &public, &items).unwrap();
        assert_eq!(
            notices.validate_for(&public, CENTER, NOW, Some(&view)),
            Err(Error::Notice(community::Error::Ledger))
        );
    }
    view.selection = Some(panel(last, claim(last, me), me));
    view.tracking.next_after = None;
    assert_eq!(
        notices.validate_for(&public, CENTER, NOW, Some(&view)),
        Err(Error::Private(private::Error::Panel))
    );

    let mut tail = snapshot(1, me, NOW, vec![]);
    tail.selection = Some(panel(first, claim(first, me), me));
    tail.tracking.request_id = 2;
    tail.tracking.after = Some(last.id);
    tail.tracking.total = 2;
    tail.validate_for(1, 5, NOW, &public, &items).unwrap();
    notices
        .validate_for(&public, CENTER, NOW, Some(&tail))
        .unwrap();
    tail.tracking.total = 0;
    assert_eq!(
        notices.validate_for(&public, CENTER, NOW, Some(&tail)),
        Err(Error::Private(private::Error::Page))
    );
}

#[test]
fn stale_private_clock_holder_generation_and_page_order_cannot_hide_conflicts() {
    let npc = resident(RoadCrew, 0, 0);
    let me = viewer(1, 5);
    let ledger = claim(npc, me);
    let public = scene(&[npc]);
    let notices = project(&[(npc, ledger)]);
    let row = hint(npc, ledger, me);
    let mut view = snapshot(1, me, NOW - 1, vec![]);
    view.validate().unwrap();
    assert_eq!(
        notices.validate_for(&public, CENTER, NOW, Some(&view)),
        Err(Error::Clock)
    );

    view.elapsed_ticks = NOW;
    view.selection = Some(panel(npc, posted(npc, NOW - 1), me));
    assert_eq!(
        notices.validate_for(&public, CENTER, NOW, Some(&view)),
        Err(Error::Private(private::Error::Panel))
    );
    view = snapshot(1, me, NOW, vec![row]);
    view.selection = Some(panel(npc, claim(npc, viewer(2, 5)), me));
    assert_eq!(
        notices.validate_for(&public, CENTER, NOW, Some(&view)),
        Err(Error::Private(private::Error::Panel))
    );
    view.selection = None;
    view.tracking.rows[0].generation += 1;
    assert_eq!(
        notices.validate_for(&public, CENTER, NOW, Some(&view)),
        Err(Error::Private(private::Error::Tracking))
    );
    let far = resident(ValleyAid, -10, 0);
    view = snapshot(1, me, NOW, vec![row, hint(far, claim(far, me), me)]);
    assert_eq!(
        notices.validate_for(&public, CENTER, NOW, Some(&view)),
        Err(Error::Private(private::Error::Page))
    );
}

// Both outer validators accept these inputs. Each visible resident has a
// matching notice, so only the independent tracking page exposes omissions.
fn check_coverage(
    position: [f32; 3],
    tracked: &[Resident],
    visible: &[Resident],
    expected: Result<(), Error>,
) {
    let me = viewer(3, 2);
    let now = clock(NOW).elapsed_ticks();
    let public = PublicScene::new(vec![], visible.to_vec()).unwrap();
    public.validate_for(position, &[]).unwrap();
    let rows = tracked
        .iter()
        .map(|&npc| hint(npc, claim(npc, me), me))
        .collect();
    let view = snapshot(4, me, now, rows);
    view.validate_for(4, 2, now, &public, &catalog()).unwrap();
    let entries: Vec<_> = visible.iter().map(|&npc| (npc, claim(npc, me))).collect();
    let notices = project(&entries);
    assert_eq!(
        notices.validate_for(&public, position, now, Some(&view)),
        expected
    );
}

#[test]
fn nearby_tracking_cannot_disappear_from_an_empty_scene() {
    let npc = resident(ValleyAid, 0, 0);
    check_coverage(CENTER, &[npc], &[], Err(Error::ResidentMismatch));
}

#[test]
fn nearby_tracking_cannot_disappear_before_the_first_notice() {
    let first = resident(ValleyAid, -VIEW_RADIUS, 0);
    let last = resident(RoadCrew, 0, 0);
    check_coverage(
        CENTER,
        &[first, last],
        &[last],
        Err(Error::ResidentMismatch),
    );
}

#[test]
fn nearby_tracking_cannot_disappear_between_notices() {
    let a = resident(ValleyAid, -1, 0);
    let b = resident(ValleyAid, 0, VIEW_RADIUS);
    let c = resident(RoadCrew, 0, 0);
    check_coverage(CENTER, &[a, b, c], &[a, c], Err(Error::ResidentMismatch));
}

#[test]
fn nearby_tracking_cannot_disappear_after_a_remote_tail_row() {
    let first = resident(ValleyAid, -1, -1);
    let remote = resident(ValleyAid, VIEW_RADIUS, -1);
    let corner = resident(RoadCrew, -1 - VIEW_RADIUS, -1 - VIEW_RADIUS);
    check_coverage(
        [-0.25, -1., -0.25],
        &[first, remote, corner],
        &[first],
        Err(Error::ResidentMismatch),
    );
}

#[test]
fn crossing_either_column_boundary_changes_coverage_at_the_negative_corner() {
    let corner = resident(RoadCrew, -1 - VIEW_RADIUS, -1 - VIEW_RADIUS);
    let falling = [-0.25, -1., -0.25];
    check_coverage(falling, &[corner], &[corner], Ok(()));
    check_coverage(falling, &[corner], &[], Err(Error::ResidentMismatch));
    // Move only the authoritative viewer one column on either axis.
    for position in [[0., -1., -0.25], [-0.25, -1., 0.]] {
        check_coverage(position, &[corner], &[], Ok(()));
    }
}

#[test]
fn remote_rows_one_column_outside_can_precede_separate_and_follow_local_claims() {
    let outside = VIEW_RADIUS + 1;
    let before = resident(ValleyAid, -outside, 0);
    let a = resident(ValleyAid, -VIEW_RADIUS, VIEW_RADIUS);
    let between = resident(ValleyAid, 0, -outside);
    let b = resident(RoadCrew, VIEW_RADIUS, VIEW_RADIUS);
    let after = resident(RoadCrew, VIEW_RADIUS, outside);
    let last = resident(RoadCrew, outside, 0);
    check_coverage(
        CENTER,
        &[before, a, between, b, after, last],
        &[a, b],
        Ok(()),
    );
    check_coverage(CENTER, &[before, between, after, last], &[], Ok(()));
}

#[test]
fn observer_bounds_match_the_scene_even_without_residents_or_a_private_stream() {
    let public = scene(&[]);
    let notices = project(&[]);
    let limit = WORLD_LIMIT as f32;
    for position in [[-limit, -2., limit - 1.], [limit - 1., 24., -limit]] {
        public.validate_for(position, &[]).unwrap();
        notices.validate_for(&public, position, NOW, None).unwrap();
    }
    for position in [
        [f32::NAN, 0., 0.],
        [0., f32::INFINITY, 0.],
        [0., 0., f32::NEG_INFINITY],
        [limit, 0., 0.],
        [-limit - 1., 0., 0.],
        [0., 0., limit],
        [0., 0., -limit - 1.],
    ] {
        assert_eq!(
            public.validate_for(position, &[]),
            Err(crate::frontier::Error::InvalidReceiver)
        );
        assert_eq!(
            notices.validate_for(&public, position, NOW, None),
            Err(Error::InvalidReceiver)
        );
    }
}
