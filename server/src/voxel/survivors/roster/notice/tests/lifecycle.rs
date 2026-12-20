use super::*;
use crate::voxel::survivors::exchange::{Access, Recipient, Session};
use exa_protocol::{community as wire, InventoryEntry, PlayerInventory};

fn deliver(r: &mut Roster, claimed: Notice, owner: Character, lives: &Lives) {
    let time = clock(r.now);
    let recipient = Recipient {
        player_id: 7,
        owner,
    };
    let mut session = Session::new(recipient, r).unwrap();
    let id = claimed.id;
    let identity = r.patrol(id).unwrap().facts().identity;
    let access = Access::Granted(identity);
    let request = |request_id, action| wire::Request {
        player_id: recipient.player_id,
        generation: owner.generation(),
        request_id,
        yaw: 0.,
        pitch: 0.,
        action,
    };
    let mut bag = PlayerInventory::default();
    bag.slots[0] = Some(InventoryEntry {
        item_id: identity.faction.relief().item_id().into(),
        quantity: 2,
        instance: None,
    });
    let view = request(1, wire::Action::View { id });
    assert!(
        session
            .handle(recipient, access, time, r, &mut bag, view)
            .unwrap()
            .success
    );
    let panel = session.panel(recipient).unwrap();
    let before = bag.clone();
    assert_eq!(read(r, id, lives), Ok(claimed));
    assert_eq!(session.panel(recipient), Some(panel));
    assert_eq!(bag, before);
    claimed
        .validate_for(&public(r, id, r.now + 41), r.now, Some(&panel), None)
        .unwrap();
    let pay = request(
        2,
        wire::Action::Deliver {
            panel: panel.key,
            serial: panel.serial,
            expected_inventory_revision: bag.revision,
        },
    );
    assert!(
        session
            .handle(recipient, access, time, r, &mut bag, pay)
            .unwrap()
            .success
    );
    assert_eq!(bag.revision, before.revision + 1);
    let reward = bag.slots[0].as_ref().unwrap();
    assert_eq!(reward.item_id, identity.faction.specialty().item_id());
    assert_eq!(reward.quantity, 2);
}

#[test]
fn empty_population_sees_expiry_and_many_caravans_without_waking_either_faction() {
    let empty = Lives::new();
    let (mut r, terrain, ids) = setup(&empty);
    let initial = r.snapshot(clock(CREATED), &empty).unwrap();
    let due = CREATED + OFFER_TICKS;
    let supply = CREATED + SUPPLY_TICKS;
    let far = CREATED + 1_000_000 * SUPPLY_TICKS;
    for (now, serial, next_supply, state) in [
        (
            CREATED,
            1,
            supply,
            Posted {
                quantity: 2,
                deadline: due,
            },
        ),
        (
            due - 1,
            1,
            supply,
            Posted {
                quantity: 2,
                deadline: due,
            },
        ),
        (due, 1, supply, Waiting { ready_at: supply }),
        (supply - 1, 1, supply, Waiting { ready_at: supply }),
        (
            supply,
            2,
            supply + SUPPLY_TICKS,
            Posted {
                quantity: 2,
                deadline: supply + OFFER_TICKS,
            },
        ),
        (
            far + 1,
            1_000_001,
            far + SUPPLY_TICKS,
            Posted {
                quantity: 2,
                deadline: far + OFFER_TICKS,
            },
        ),
        (
            far + OFFER_TICKS,
            1_000_001,
            far + SUPPLY_TICKS,
            Waiting {
                ready_at: far + SUPPLY_TICKS,
            },
        ),
    ] {
        r.advance(clock(now)).unwrap();
        for id in ids {
            assert_eq!(
                read(&r, id, &empty),
                Ok(Notice {
                    id,
                    created_at: CREATED,
                    tick: now,
                    serial,
                    next_supply,
                    state
                })
            );
        }
    }
    let time = clock(r.now);
    let saved = r.snapshot(time, &empty).unwrap();
    assert_eq!(saved.residents, initial.residents);
    assert!(saved.scores.is_empty());
    let mut reopened = Roster::restore(SEED, time, &empty, &saved, &terrain, FREE).unwrap();
    for id in ids {
        assert_eq!(read(&reopened, id, &empty), read(&r, id, &empty));
    }
    let viewer = reopened.start_life(A, CharacterLife::default()).unwrap();
    for id in ids {
        compare_panel(&mut reopened, read(&r, id, &empty).unwrap(), viewer, false);
    }
}

#[test]
fn claims_survive_supply_and_reopen_and_delivery_changes_the_next_quote() {
    let lives = lives();
    let (mut r, terrain, ids) = setup(&lives);
    let (a, b) = (who(A), who(B));
    for id in ids {
        act(&mut r, id, a, Action::Accept(1));
    }
    let supply = CREATED + SUPPLY_TICKS;
    for now in [supply - 1, supply] {
        r.advance(clock(now)).unwrap();
        for id in ids {
            let claimed = read(&r, id, &lives).unwrap();
            assert_eq!(
                claimed.state,
                Claimed {
                    quantity: 2,
                    deadline: CREATED + DELIVERY_TICKS
                }
            );
            assert_eq!(
                claimed.next_supply,
                if now == supply {
                    supply + SUPPLY_TICKS
                } else {
                    supply
                }
            );
            assert_eq!(r.read(id).unwrap().ledger.fields().tick, CREATED);
        }
    }
    let time = clock(supply);
    let saved = r.snapshot(time, &lives).unwrap();
    let mut reopened = Roster::restore(SEED, time, &lives, &saved, &terrain, FREE).unwrap();
    for id in ids {
        let claimed = read(&reopened, id, &lives).unwrap();
        assert_eq!(read(&r, id, &lives), Ok(claimed));
        compare_panel(&mut reopened, claimed, a, true);
        compare_panel(&mut reopened, claimed, b, false);
        deliver(&mut reopened, claimed, a, &lives);
        let closed = read(&reopened, id, &lives).unwrap();
        assert_eq!(
            closed.state,
            Waiting {
                ready_at: supply + COOLDOWN_TICKS
            }
        );
        compare_panel(&mut reopened, closed, a, false);
    }
    for faction in Faction::ALL {
        assert_eq!(reopened.standing(a).unwrap().reputation.score(faction), 1);
    }
    // The cooldown can be over while no relief is missing.
    let arrival = supply + SUPPLY_TICKS;
    for now in [supply + COOLDOWN_TICKS, arrival - 1, arrival] {
        reopened.advance(clock(now)).unwrap();
        for id in ids {
            let notice = read(&reopened, id, &lives).unwrap();
            if now < arrival {
                assert_eq!(
                    notice.state,
                    Waiting {
                        ready_at: supply + COOLDOWN_TICKS
                    }
                );
            } else {
                assert_eq!(notice.serial, 2);
                assert_eq!(
                    notice.state,
                    Posted {
                        quantity: 1,
                        deadline: arrival + OFFER_TICKS
                    }
                );
            }
            compare_panel(&mut reopened, notice, a, false);
        }
    }
}

#[test]
fn overdue_claim_rejects_reads_until_the_world_charges_exactly_once() {
    let lives = lives();
    let (mut r, _, ids) = setup(&lives);
    let owner = who(A);
    let due = CREATED + DELIVERY_TICKS;
    for id in ids {
        act(&mut r, id, owner, Action::Accept(1));
    }
    r.advance(clock(due - 1)).unwrap();
    for id in ids {
        let last = read(&r, id, &lives).unwrap();
        assert_eq!(
            last.state,
            Claimed {
                quantity: 2,
                deadline: due
            }
        );
        let row = public(&r, id, due + 41);
        for wrong in [due - 2, due] {
            assert_eq!(
                r.notice(clock(wrong), &row, due + 41),
                Err(Error::InvalidClock)
            );
        }
    }
    // Fault injection: the calendar was published without processing the batch.
    r.now = due;
    for id in ids {
        assert_eq!(read(&r, id, &lives), Err(Error::Stale));
    }
    assert_eq!(r.pending(owner).collect::<Vec<_>>(), ids);
    for faction in Faction::ALL {
        assert_eq!(r.standing(owner).unwrap().reputation.score(faction), 0);
    }
    r.now = due - 1;
    r.advance(clock(due)).unwrap();
    let settled = r.snapshot(clock(due), &lives).unwrap();
    for id in ids {
        assert_eq!(
            read(&r, id, &lives).unwrap().state,
            Waiting {
                ready_at: due + COOLDOWN_TICKS
            }
        );
    }
    r.advance(clock(due)).unwrap();
    assert_eq!(settled, r.snapshot(clock(due), &lives).unwrap());
    assert!(r.claims.is_empty() && r.deadlines.is_empty());
    for faction in Faction::ALL {
        assert_eq!(r.standing(owner).unwrap().reputation.score(faction), -1);
    }
}

#[test]
fn retirement_closes_the_old_claim_and_the_successor_can_take_a_new_issue() {
    let mut lives = lives();
    let (mut r, _, [id, other]) = setup(&lives);
    let old = who(A);
    act(&mut r, id, old, Action::Accept(1));
    let shared = read(&r, id, &lives).unwrap();
    let time = clock(CREATED);
    r.retire(time, old).unwrap();
    lives.get_mut(&A).unwrap().died_at = Some(time);
    let closed = read(&r, id, &lives).unwrap();
    assert_eq!(
        closed.state,
        Waiting {
            ready_at: CREATED + COOLDOWN_TICKS
        }
    );
    assert_eq!(
        r.standing(old)
            .unwrap()
            .reputation
            .score(Faction::ValleyAid),
        -1
    );
    let next = CharacterLife {
        generation: 2,
        died_at: None,
    };
    lives.insert(A, next);
    let heir = r.start_life(A, next).unwrap();
    assert_eq!(read(&r, id, &lives), Ok(closed));
    assert_eq!(
        r.tracking_page(time, A, old, None, None),
        Err(Error::InvalidLife)
    );
    act(&mut r, other, heir, Action::Accept(1));
    let fresh = read(&r, other, &lives).unwrap();
    assert_eq!(fresh.state, shared.state);
    compare_panel(&mut r, fresh, heir, true);
    // Same public facts with a different UUID and generation.
    let alternate = super::lives();
    let (mut second, _, _) = setup(&alternate);
    act(&mut second, other, who(B), Action::Accept(1));
    let theirs = read(&second, other, &alternate).unwrap();
    assert_eq!(
        rmp_serde::to_vec(&fresh).unwrap(),
        rmp_serde::to_vec(&theirs).unwrap()
    );
    assert_eq!(
        r.standing(heir)
            .unwrap()
            .reputation
            .score(Faction::ValleyAid),
        0
    );
}
