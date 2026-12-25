use super::*;
use crate::voxel::survivors::exchange::{Access, Recipient, Session};
use exa_model::community::Good;
use exa_protocol::{community as wire, InventoryEntry, PlayerInventory};

#[test]
fn tracking_survives_access_loss_and_only_real_delivery_updates_the_next_page() {
    let (mut r, terrain, [first, middle, last]) = setup::<3>();
    let recipient = Recipient {
        player_id: 7,
        owner: who(A),
    };
    let mut session = Session::new(recipient, &r).unwrap();
    let mut bag = PlayerInventory::default();
    bag.slots[0] = Some(InventoryEntry {
        item_id: Good::Drink.item_id().into(),
        quantity: 2,
        instance: None,
    });
    let now = clock(0);
    let granted = Access::Granted(r.patrol(middle).unwrap().facts().identity);
    let request = |request_id, action| wire::Request {
        player_id: recipient.player_id,
        generation: recipient.owner.generation(),
        request_id,
        yaw: 0.,
        pitch: 0.,
        action,
    };
    let view = wire::Action::View { id: middle };
    let deliver = |panel: wire::Panel| wire::Action::Deliver {
        panel: panel.key,
        serial: panel.serial,
        expected_inventory_revision: 0,
    };

    accept(&mut r, 0, last, who(A));
    assert!(
        session
            .handle(recipient, granted, now, &mut r, &mut bag, request(1, view))
            .unwrap()
            .success
    );
    let posted = session.panel(recipient).unwrap();
    let claim = wire::Action::Accept {
        panel: posted.key,
        serial: posted.serial,
    };
    assert!(
        session
            .handle(recipient, granted, now, &mut r, &mut bag, request(2, claim))
            .unwrap()
            .success
    );
    let mine = session.panel(recipient).unwrap();
    let initial = bag.clone();
    let cursor = page(&r, 0, None, Some(1));
    assert_eq!((cursor.total, cursor.next_after), (2, Some(middle)));
    assert_eq!(session.panel(recipient), Some(mine));
    assert!(
        !session
            .handle(
                recipient,
                Access::Denied,
                now,
                &mut r,
                &mut bag,
                request(3, deliver(mine))
            )
            .unwrap()
            .success
    );
    assert!(session.panel(recipient).is_none());
    assert_eq!(cursor, page(&r, 0, None, Some(1)));
    assert_eq!(bag, initial);

    // A new claim below the cursor needs a restart. Return to the resident
    // and refresh access independently before delivering the cursor's order.
    accept(&mut r, 0, first, who(A));
    assert!(
        session
            .handle(recipient, granted, now, &mut r, &mut bag, request(4, view))
            .unwrap()
            .success
    );
    let reopened = session.panel(recipient).unwrap();
    assert_ne!(reopened.key.token, mine.key.token);
    assert!(
        session
            .handle(
                recipient,
                granted,
                now,
                &mut r,
                &mut bag,
                request(5, deliver(reopened))
            )
            .unwrap()
            .success
    );
    let paid = bag.clone();
    let tail = page(&r, 0, cursor.next_after, None);
    assert_eq!(ids_of(&tail), [last]);
    assert_eq!((tail.total, tail.next_after), (2, None));
    assert_eq!((tail.scores.valley_aid, tail.scores.road_crew), (1, 0));
    assert_eq!(ids_of(&page(&r, 0, None, None)), [first, last]);
    assert_eq!(bag, paid);
    assert_eq!(bag.revision, initial.revision + 1);
    let reward = bag.slots[0].as_ref().unwrap();
    assert_eq!(reward.item_id, Good::Bandage.item_id());
    assert_eq!(reward.quantity, 2);
    let saved = r.snapshot(now, &lives()).unwrap();
    let restored = Roster::restore(SEED, now, &lives(), &saved, &terrain, FREE).unwrap();
    assert_eq!(tail, page(&restored, 0, cursor.next_after, None));
}
