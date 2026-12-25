use super::*;
use exa_model::community::{
    Faction::{RoadCrew, ValleyAid},
    TradeError,
};
use relief::{COOLDOWN_TICKS, DELIVERY_TICKS, OFFER_TICKS, SUPPLY_TICKS};
use serde::de::DeserializeOwned;
use std::fmt::Debug;

mod wire;

const BIG: u64 = (1 << 53) + 1;
const FEET: [f32; 3] = [-308.5, 26.002, -153.5];
const AID: u32 = 0x827e_c7f6;
const CREW: u32 = 0x837e_c7f6;

fn roundtrip<T: Debug + PartialEq + Serialize + DeserializeOwned>(row: &T, limit: usize) -> T {
    let bytes = rmp_serde::to_vec(row).unwrap();
    println!(
        "{} {} / {limit} bytes",
        std::any::type_name::<T>(),
        bytes.len()
    );
    assert!(bytes.len() <= limit);
    let decoded = rmp_serde::from_slice::<T>(&bytes).unwrap();
    assert_eq!(&decoded, row);
    decoded
}

fn rejected<T: Serialize + DeserializeOwned>(row: &T) {
    let bytes = rmp_serde::to_vec(row).unwrap();
    assert!(rmp_serde::from_slice::<T>(&bytes).is_err(), "{bytes:?}");
}

fn actor(uuid: u8, generation: u32) -> Standing {
    Standing {
        owner: Character::new([uuid; 16], generation).unwrap(),
        reputation: Reputation::from_scores(2, -2).unwrap(),
    }
}

fn key(id: u32) -> PanelKey {
    PanelKey {
        id,
        token: BIG,
        revision: 2,
    }
}

fn request(action: Action) -> Request {
    Request {
        player_id: i32::MAX as u32,
        generation: u32::MAX,
        request_id: MAX,
        yaw: -std::f32::consts::TAU,
        pitch: 1.5,
        action,
    }
}

fn fresh(faction: Faction) -> Relief {
    Relief::new(Stock::new(faction), 0).unwrap()
}

#[test]
fn residents_match_real_negative_home_and_expose_only_e1c_fields() {
    for (id, faction) in [(AID, 1), (CREW, 2)] {
        for greeting in [false, true] {
            let row = Resident {
                id,
                faction,
                position: FEET,
                yaw: -std::f32::consts::PI,
                greeting,
            };
            roundtrip(&row, 32);
            assert_eq!(
                rmp_serde::to_vec(&row).unwrap(),
                rmp_serde::to_vec(&(id, faction, FEET, row.yaw, greeting)).unwrap()
            );
            for bad in [0, 1, 0x817e_c7f6, id ^ 0x0100_0000, id + 1] {
                rejected(&Resident { id: bad, ..row });
            }
            rejected(&Resident { faction: 3, ..row });
            for value in [f32::NAN, f32::INFINITY, f32::NEG_INFINITY, 4.0] {
                rejected(&Resident { yaw: value, ..row });
            }
            for position in [
                [f32::NAN, 26., -153.5],
                [-308.5, 128., -153.5],
                [-308.5, -0.1, -153.5],
                [-308.5, 26., f32::INFINITY],
                [32768., 0., 0.],
            ] {
                rejected(&Resident { position, ..row });
            }
        }
    }
}

#[test]
fn recipient_scores_are_independent_even_without_a_panel() {
    let visitor = actor(0xab, u32::MAX);
    let scores = roundtrip(&Scores::from(visitor), 12);
    assert_eq!(scores.reputation(), Ok(visitor.reputation));
    assert_eq!((scores.valley_aid, scores.road_crew), (2, -2));
    rejected(&Scores {
        generation: 0,
        ..scores
    });
    rejected(&Scores {
        valley_aid: -3,
        ..scores
    });
    rejected(&Scores {
        road_crew: 3,
        ..scores
    });
}

#[test]
fn posted_terms_and_both_trade_previews_use_model_rules() {
    let visitor = actor(9, 4);
    for (id, faction) in [(AID, ValleyAid), (CREW, RoadCrew)] {
        let initial = fresh(faction);
        let panel = Panel::from_ledger(
            PanelKey {
                revision: 1,
                ..key(id)
            },
            initial,
            visitor,
        )
        .unwrap();
        let decoded = roundtrip(&panel, 160);
        assert!(matches!(
            decoded.phase,
            Phase::Active {
                holder: Holder::Posted,
                ..
            }
        ));
        let (npc, player) = decoded.preview_at(OFFER_TICKS - 1).unwrap();
        assert_eq!(npc.terms(), initial.terms());
        assert_eq!(npc.deadline(), Some(OFFER_TICKS));
        assert_eq!(npc.next_supply(), SUPPLY_TICKS);
        assert_eq!(npc.fields().stock, initial.fields().stock);
        assert_eq!(player.reputation, visitor.reputation);
        for offer in [Trade::Basic, Trade::Trusted] {
            let actual = npc.preview_trade(OFFER_TICKS - 1, offer.into(), player.reputation);
            if offer == Trade::Trusted && faction == RoadCrew {
                assert_eq!(actual, Err(relief::Error::Trade(TradeError::TrustRequired)));
            } else {
                assert_eq!(actual.unwrap().terms, Offer::from(offer).terms(faction));
            }
        }
        assert_eq!(decoded.preview_at(OFFER_TICKS), Err(Error::Time));
        assert_eq!(
            npc.accept(OFFER_TICKS - 1, 2, player.owner),
            Err(relief::Error::StaleRequest)
        );
        let waiting = initial.advance(OFFER_TICKS, None).unwrap().after;
        let idle = roundtrip(&Panel::from_ledger(key(id), waiting, visitor).unwrap(), 160);
        assert_eq!(
            idle.phase,
            Phase::Waiting {
                ready_at: SUPPLY_TICKS
            }
        );
        assert_eq!(idle.preview_at(SUPPLY_TICKS), Err(Error::Time));
        let supplied = waiting.advance(SUPPLY_TICKS, None).unwrap();
        assert_eq!(supplied.supply.arrivals, 1);
        let next = roundtrip(
            &Panel::from_ledger(key(id), supplied.after, visitor).unwrap(),
            160,
        );
        assert_eq!(next.serial, 2);
        assert_eq!(next.preview_at(next.tick).unwrap().0, supplied.after);
    }
}

#[test]
fn reserved_stock_and_later_one_unit_claim_survive_refresh() {
    let visitor = actor(9, 4);
    let mut ledger = fresh(ValleyAid);
    for _ in 0..6 {
        ledger = ledger
            .preview_trade(0, Offer::Basic, visitor.reputation)
            .unwrap()
            .after;
    }
    let offered = Panel::from_ledger(key(AID), ledger, visitor).unwrap();
    let (npc, me) = offered.preview_at(0).unwrap();
    assert_eq!(
        npc.preview_trade(0, Offer::Basic, me.reputation),
        Err(relief::Error::Reserved)
    );

    let accepted = ledger.accept(0, 1, visitor.owner).unwrap();
    let (delivery, latest) = accepted.preview_delivery(0, 1, visitor).unwrap();
    let waiting = delivery.after.advance(COOLDOWN_TICKS, None).unwrap().after;
    let idle = roundtrip(&Panel::from_ledger(key(AID), waiting, latest).unwrap(), 160);
    assert_eq!(idle.preview_at(COOLDOWN_TICKS).unwrap().0.request(), None);
    assert_eq!(idle.preview_at(SUPPLY_TICKS), Err(Error::Time));
    let posted = waiting.advance(SUPPLY_TICKS, None).unwrap().after;
    let claimed = posted.accept(SUPPLY_TICKS, 2, latest.owner).unwrap();
    let panel = roundtrip(&Panel::from_ledger(key(AID), claimed, latest).unwrap(), 160);
    assert_eq!(panel.preview_at(2 * SUPPLY_TICKS), Err(Error::Time));
    let arrived = claimed.advance(2 * SUPPLY_TICKS, None).unwrap().after;
    let refreshed = roundtrip(&Panel::from_ledger(key(AID), arrived, latest).unwrap(), 160);
    let (npc, me) = refreshed.preview_at(refreshed.tick).unwrap();
    assert_eq!(refreshed.stock.drinks, 0);
    assert_eq!(npc.terms().unwrap().player_pays.quantity.get(), 1);
    assert_eq!(
        npc.preview_delivery(refreshed.tick, 2, me).unwrap().0.terms,
        claimed.terms().unwrap()
    );
}

#[test]
fn relative_ownership_never_exposes_a_uuid_or_another_generation() {
    let visitor = actor(0xa1, 7);
    for (id, faction) in [(AID, ValleyAid), (CREW, RoadCrew)] {
        let panel = |owner: Standing| {
            let ledger = fresh(faction).accept(0, 1, owner.owner).unwrap();
            Panel::from_ledger(key(id), ledger, visitor).unwrap()
        };
        let mine = roundtrip(&panel(visitor), 160);
        assert!(matches!(
            mine.phase,
            Phase::Active {
                holder: Holder::Mine { accepted_at: 0 },
                ..
            }
        ));
        let (npc, me) = mine.preview_at(1).unwrap();
        assert_ne!(me.owner, visitor.owner);
        assert_eq!(npc.deadline(), Some(DELIVERY_TICKS));
        let (deal, standing) = npc.preview_delivery(1, mine.serial, me).unwrap();
        assert_eq!(Some(deal.terms), npc.terms());
        assert_eq!(
            standing.reputation.score(faction),
            if faction == ValleyAid { 2 } else { -1 }
        );
        assert_eq!(mine.preview_at(DELIVERY_TICKS), Err(Error::Time));
        let other = roundtrip(&panel(actor(0xa1, 6)), 160);
        assert!(matches!(
            other.phase,
            Phase::Active {
                holder: Holder::Other { accepted_at: 0 },
                ..
            }
        ));
        assert_eq!(other, panel(actor(0xb2, 7)));
        assert_eq!(
            rmp_serde::to_vec(&other).unwrap(),
            rmp_serde::to_vec(&panel(actor(0xc3, u32::MAX))).unwrap()
        );
        let (npc, me) = other.preview_at(1).unwrap();
        assert_eq!(
            npc.preview_delivery(1, other.serial, me),
            Err(relief::Error::WrongOwner)
        );

        // Replace even the recipient UUID: identical wire bytes for the same relative facts.
        let alternate = actor(0xb2, 7);
        let same = Panel::from_ledger(
            key(id),
            fresh(faction).accept(0, 1, alternate.owner).unwrap(),
            alternate,
        )
        .unwrap();
        assert_eq!(
            rmp_serde::to_vec(&mine).unwrap(),
            rmp_serde::to_vec(&same).unwrap()
        );
    }
}

#[test]
fn only_the_current_claimant_can_preview_the_last_tick_before_delivery_expires() {
    let claimant = actor(0x71, 4);
    let successor = actor(0x71, 5);
    let accepted_at = OFFER_TICKS - 1;
    let ledger = fresh(RoadCrew)
        .advance(accepted_at, None)
        .unwrap()
        .after
        .accept(accepted_at, 1, claimant.owner)
        .unwrap();
    let end = accepted_at + DELIVERY_TICKS;
    assert_eq!(ledger.deadline(), Some(end));
    // The original display crossed a replenishment. Get a confirmed refresh
    // before stepping one more tick with unchanged stock and standing.
    let original = Panel::from_ledger(key(CREW), ledger, claimant).unwrap();
    assert_eq!(original.preview_at(end - 1), Err(Error::Time));
    let current = ledger.advance(end - 2, None).unwrap().after;
    let refreshed = PanelKey {
        id: CREW,
        token: BIG + 1,
        revision: 3,
    };
    for visitor in [claimant, successor] {
        let row = roundtrip(
            &Panel::from_ledger(refreshed, current, visitor).unwrap(),
            160,
        );
        let (npc, me) = row.preview_at(end - 1).unwrap();
        assert_eq!(npc.fields().tick, end - 1);
        let preview = npc.preview_delivery(end - 1, row.serial, me);
        if visitor == claimant {
            assert_eq!(preview.unwrap().0.terms, ledger.terms().unwrap());
        } else {
            assert_eq!(preview, Err(relief::Error::WrongOwner));
        }
        assert_eq!(row.preview_at(end), Err(Error::Time));
    }
}

fn reject_late_close(row: Panel) {
    let Phase::Waiting { ready_at } = row.phase else {
        panic!()
    };
    let fields = relief::Fields {
        stock: Stock::from_fields(row.faction, row.stock.into()).unwrap(),
        created_at: row.created_at,
        tick: row.tick,
        serial: row.serial,
        phase: relief::Phase::Waiting { ready_at },
    };
    let ledger = Relief::restore(fields, row.tick, None).unwrap();
    let bytes = rmp_serde::to_vec(&row).unwrap();
    // Exercise all three paths even when reproducing a bad acceptance.
    assert_eq!(
        (
            row.preview_at(row.tick).err(),
            rmp_serde::from_slice::<Panel>(&bytes).is_err(),
            Panel::from_ledger(row.key, ledger, actor(9, 1)).err(),
        ),
        (Some(Error::Ledger), true, Some(Error::Ledger))
    );
}

#[test]
fn first_cooldown_rejects_late_initial_stock_panels() {
    let tick = OFFER_TICKS + DELIVERY_TICKS;
    for (id, faction) in [(AID, ValleyAid), (CREW, RoadCrew)] {
        let first = Panel::from_ledger(key(id), fresh(faction), actor(9, 1)).unwrap();
        for revision in [1, 2, 3] {
            reject_late_close(Panel {
                key: PanelKey {
                    revision,
                    ..key(id)
                },
                tick,
                phase: Phase::Waiting {
                    ready_at: tick + COOLDOWN_TICKS,
                },
                ..first
            });
        }
    }
}

#[test]
fn first_cooldown_keeps_the_last_timeout_even_at_the_wire_limit() {
    let actor = actor(9, 1);
    for (id, faction) in [(AID, ValleyAid), (CREW, RoadCrew)] {
        for created in [37, MAX - OFFER_TICKS - DELIVERY_TICKS - COOLDOWN_TICKS] {
            let last = created + OFFER_TICKS - 1;
            let due = last + DELIVERY_TICKS;
            let ready_at = due + COOLDOWN_TICKS;
            let accepted = Relief::new(Stock::new(faction), created)
                .unwrap()
                .advance(last, None)
                .unwrap()
                .after
                .accept(last, 1, actor.owner)
                .unwrap();
            assert_eq!(accepted.deadline(), Some(due));
            let update = accepted.advance(due + 1, Some(actor)).unwrap();
            let key = PanelKey {
                revision: 3,
                ..key(id)
            };
            let panel = Panel::from_ledger(key, update.after, update.default.unwrap()).unwrap();
            let row = roundtrip(&panel, 160);
            assert_eq!(row.phase, Phase::Waiting { ready_at });
            assert_eq!(row.preview_at(due + 1).unwrap().0, update.after);
            assert_eq!(
                row.preview_at(ready_at - 1).unwrap().0.fields().tick,
                ready_at - 1
            );
            assert_eq!(row.preview_at(ready_at), Err(Error::Time));
            reject_late_close(Panel {
                phase: Phase::Waiting {
                    ready_at: ready_at + 1,
                },
                ..row
            });
        }
    }
}

#[test]
fn first_cooldown_allows_past_ready_time_and_later_claim_timeouts() {
    let created = 37;
    let actor = actor(9, 1);
    for (id, faction) in [(AID, ValleyAid), (CREW, RoadCrew)] {
        let claimed = Relief::new(Stock::new(faction), created)
            .unwrap()
            .accept(created, 1, actor.owner)
            .unwrap();
        let (deal, latest) = claimed.preview_delivery(created, 1, actor).unwrap();
        let ready_at = created + COOLDOWN_TICKS;
        let waiting = deal.after.advance(ready_at + 1, None).unwrap().after;
        let panel = Panel::from_ledger(
            PanelKey {
                revision: 3,
                ..key(id)
            },
            waiting,
            latest,
        )
        .unwrap();
        let row = roundtrip(&panel, 160);
        assert_eq!(row.phase, Phase::Waiting { ready_at });
        assert_eq!(row.preview_at(row.tick).unwrap().0, waiting);
        for bad in [0, ready_at - 1, u64::MAX] {
            let invalid = Panel {
                phase: Phase::Waiting { ready_at: bad },
                ..row
            };
            let error = if bad > MAX {
                Error::Time
            } else {
                Error::Ledger
            };
            assert_eq!(invalid.preview_at(row.tick), Err(error));
            rejected(&invalid);
        }

        let next = created + SUPPLY_TICKS;
        let second = waiting
            .advance(next, None)
            .unwrap()
            .after
            .accept(next, 2, latest.owner)
            .unwrap();
        let due = next + DELIVERY_TICKS;
        let expired = second.advance(due, Some(latest)).unwrap();
        let panel = Panel::from_ledger(
            PanelKey {
                revision: 6,
                ..key(id)
            },
            expired.after,
            expired.default.unwrap(),
        )
        .unwrap();
        let row = roundtrip(&panel, 160);
        assert_eq!(row.serial, 2);
        assert_eq!(
            row.phase,
            Phase::Waiting {
                ready_at: due + COOLDOWN_TICKS
            }
        );
        assert_eq!(row.preview_at(due).unwrap().0, expired.after);
    }
}

#[test]
fn remote_tracking_is_private_and_expires_with_the_claim() {
    let visitor = actor(0x41, u32::MAX);
    for (id, faction) in [(AID, ValleyAid), (CREW, RoadCrew)] {
        let initial = Relief::new(Stock::new(faction), BIG).unwrap();
        let track = |ledger, owner| Tracking::from_ledger(id, FEET, ledger, owner);
        assert!(track(initial, visitor.owner).is_err());
        let accepted = initial.accept(BIG, 1, visitor.owner).unwrap();
        assert!(track(accepted, actor(0x41, 1).owner).is_err());
        assert!(track(accepted, actor(0x42, u32::MAX).owner).is_err());
        let row = roundtrip(&track(accepted, visitor.owner).unwrap(), 72);
        assert_eq!(
            (row.tick, row.deadline, row.serial, row.quantity),
            (BIG, BIG + DELIVERY_TICKS, 1, 2)
        );
        assert_eq!(row.position, FEET);
        for bad in [
            Tracking {
                generation: 0,
                ..row
            },
            Tracking { id: id + 1, ..row },
            Tracking { quantity: 0, ..row },
            Tracking { quantity: 3, ..row },
            Tracking { serial: 0, ..row },
            Tracking { serial: MAX, ..row },
            Tracking {
                tick: BIG - 1,
                ..row
            },
            Tracking {
                tick: row.deadline,
                ..row
            },
            Tracking { deadline: 0, ..row },
            Tracking {
                deadline: MAX + 1,
                ..row
            },
        ] {
            rejected(&bad);
        }
        let expired = accepted.advance(row.deadline, Some(visitor)).unwrap();
        assert!(expired.default.is_some());
        assert!(track(expired.after, visitor.owner).is_err());
    }
}

#[test]
fn exact_large_values_and_derived_deadlines_fit_signed_integers() {
    let visitor = actor(5, u32::MAX);
    let key = PanelKey {
        token: MAX,
        revision: BIG,
        id: CREW,
    };
    let tick = BIG * COOLDOWN_TICKS + 1;
    let posted = fresh(RoadCrew).advance(tick, None).unwrap().after;
    let accepted = posted
        .accept(tick, posted.fields().serial, visitor.owner)
        .unwrap();
    let panel = roundtrip(&Panel::from_ledger(key, accepted, visitor).unwrap(), 160);
    assert_eq!(panel.tick, tick);
    assert_eq!(panel.key, key);
    assert_eq!(
        panel.preview_at(tick).unwrap().0.deadline(),
        Some(tick + DELIVERY_TICKS)
    );
    assert_eq!(panel.preview_at(tick - 1), Err(Error::Time));
    assert_eq!(panel.preview_at(MAX + 1), Err(Error::Time));
    let too_late = Relief::new(Stock::new(RoadCrew), MAX).unwrap();
    assert_eq!(Panel::from_ledger(key, too_late, visitor), Err(Error::Time));
    let near_limit = Relief::new(Stock::new(RoadCrew), MAX - SUPPLY_TICKS).unwrap();
    assert!(Panel::from_ledger(key, near_limit, visitor).is_ok());
    let overflow = near_limit
        .accept(MAX - SUPPLY_TICKS, 1, visitor.owner)
        .unwrap();
    assert_eq!(Panel::from_ledger(key, overflow, visitor), Err(Error::Time));
}
