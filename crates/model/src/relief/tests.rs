use super::*;
use crate::community::{
    Faction::{self, RoadCrew, ValleyAid},
    Good::{self, Bandage, Berries, Drink, Plank, Ration, Scrap},
    StockFields,
};
use crate::item::ITEM_STACK_LIMIT as CAP;

fn actor(id: u8, generation: u32) -> Standing {
    Standing {
        owner: Character::new([id; 16], generation).unwrap(),
        reputation: Reputation::default(),
    }
}

fn bundle(good: Good, quantity: u32) -> Bundle {
    Bundle {
        good,
        quantity: NonZeroU32::new(quantity).unwrap(),
    }
}

fn valley(drinks: u32, bandages: u32) -> Stock {
    Stock::from_fields(
        1,
        StockFields {
            drinks,
            bandages,
            ..StockFields::default()
        },
    )
    .unwrap()
}

fn fresh(faction: Faction) -> Relief {
    Relief::new(Stock::new(faction), 0).unwrap()
}

fn restored(ledger: Relief) -> Relief {
    let owner = ledger.request().and_then(|r| r.claim).map(|c| c.owner);
    let loaded = Relief::restore(ledger.fields(), ledger.fields().tick, owner).unwrap();
    assert_eq!(loaded, ledger);
    loaded
}

#[test]
fn first_notice_and_delivery_are_faction_local_and_atomic() {
    for (faction, other, pays, receives) in [
        (ValleyAid, RoadCrew, Drink, Bandage),
        (RoadCrew, ValleyAid, Ration, Scrap),
    ] {
        let ledger = fresh(faction);
        let player = actor(1, 7);
        let terms = Terms {
            player_pays: bundle(pays, 2),
            player_receives: bundle(receives, 2),
        };
        assert_eq!(ledger.terms(), Some(terms));
        assert_eq!(ledger.fields().serial, 1);
        assert_eq!(
            ledger.preview_delivery(0, 1, player),
            Err(Error::NotClaimed)
        );
        let active = ledger.accept(0, 1, player.owner).unwrap();
        assert_eq!(active.fields().stock, ledger.fields().stock);
        let preview = active.preview_delivery(0, 1, player).unwrap();
        // Outer bag refused the reward. Drop the preview, then retry from authority.
        assert_eq!(restored(active).fields().stock.count(receives), 8);
        assert_eq!(active.fields().stock.count(pays), 0);
        assert_eq!(player.reputation, Reputation::default());
        let (deal, updated) = active.preview_delivery(0, 1, player).unwrap();
        assert_eq!(preview, (deal, updated));
        assert_eq!(deal.terms, terms);
        let after = restored(deal.after);
        assert_eq!(after.fields().stock.count(pays), 2);
        assert_eq!(after.fields().stock.count(receives), 6);
        assert_eq!(updated.reputation.score(faction), 1);
        assert_eq!(updated.reputation.score(other), 0);
        assert_eq!(
            after.preview_delivery(0, 1, updated),
            Err(Error::StaleRequest)
        );
        assert!(after
            .preview_trade(0, Offer::Trusted, updated.reputation)
            .is_ok());
    }
}

#[test]
fn one_shared_claim_exact_life_and_no_prior_serial_replay() {
    let a = actor(1, 3);
    let b = actor(2, 3);
    let successor = actor(1, 4);
    let offered = fresh(ValleyAid);
    let active = offered.accept(0, 1, a.owner).unwrap();
    for player in [a, b, successor] {
        assert_eq!(
            active.accept(0, 1, player.owner),
            Err(Error::AlreadyClaimed)
        );
    }
    for wrong in [b, successor] {
        assert_eq!(active.preview_delivery(0, 1, wrong), Err(Error::WrongOwner));
        assert_eq!(active.preview_death(0, 1, wrong), Err(Error::WrongOwner));
    }
    let (closed, retired) = active.preview_death(0, 1, a).unwrap();
    assert_eq!(retired.reputation.score(ValleyAid), -1);
    assert_eq!(successor.reputation.score(ValleyAid), 0);
    assert_eq!(closed.fields().stock.count(Bandage), 7);
    assert_eq!(closed.preview_death(0, 1, a), Err(Error::StaleRequest));
    assert!(closed
        .advance(COOLDOWN_TICKS - 1, None)
        .unwrap()
        .after
        .request()
        .is_none());
    let now = COOLDOWN_TICKS;
    let next = closed.advance(now, None).unwrap().after;
    assert_eq!(next.fields().serial, 2);
    assert_eq!(
        next.accept(now, 1, successor.owner),
        Err(Error::StaleRequest)
    );
    let claimed = next.accept(now, 2, successor.owner).unwrap();
    assert_eq!(
        claimed.preview_delivery(now, 1, successor),
        Err(Error::StaleRequest)
    );
    assert_eq!(claimed.preview_delivery(now, 2, a), Err(Error::WrongOwner));
    assert!(claimed.preview_delivery(now, 2, successor).is_ok());
}

#[test]
fn both_trade_paths_respect_reservations_and_live_reputation() {
    let neutral = actor(3, 1);
    let trusted = Reputation::from_scores(0, 1).unwrap();
    let mut ledger = fresh(RoadCrew);
    assert_eq!(
        ledger.preview_trade(0, Offer::Trusted, neutral.reputation),
        Err(Error::Trade(TradeError::TrustRequired))
    );
    for _ in 0..3 {
        for offer in Offer::ALL {
            let deal = ledger.preview_trade(0, offer, trusted).unwrap();
            assert_eq!(deal.terms, offer.terms(RoadCrew));
            ledger = deal.after;
        }
    }
    let stock = ledger.fields().stock;
    assert_eq!(
        (stock.count(Plank), stock.count(Berries), stock.count(Scrap)),
        (12, 9, 2)
    );
    let active = ledger.accept(0, 1, neutral.owner).unwrap();
    for state in [ledger, active] {
        for offer in Offer::ALL {
            assert_eq!(
                restored(state).preview_trade(0, offer, trusted),
                Err(Error::Reserved)
            );
        }
    }
    let (deal, _) = active.preview_delivery(0, 1, neutral).unwrap();
    assert_eq!(deal.after.fields().stock.count(Scrap), 0);
    assert_eq!(
        deal.after.preview_trade(0, Offer::Basic, trusted),
        Err(Error::Trade(TradeError::Insufficient(Scrap)))
    );
}

#[test]
fn unclaimed_deadline_is_exclusive_and_releases_without_default() {
    let a = actor(1, 1);
    let start = fresh(ValleyAid);
    assert_eq!(start.deadline(), Some(OFFER_TICKS));
    assert_eq!(
        start.accept(OFFER_TICKS, 1, a.owner),
        Err(Error::InvalidTime)
    );
    assert_eq!(
        start.preview_trade(1, Offer::Basic, a.reputation),
        Err(Error::InvalidTime)
    );
    let last = OFFER_TICKS - 1;
    let active = start
        .advance(last, None)
        .unwrap()
        .after
        .accept(last, 1, a.owner)
        .unwrap();
    assert_eq!(active.deadline(), Some(last + DELIVERY_TICKS));
    let update = start.advance(OFFER_TICKS, Some(a)).unwrap();
    assert_eq!((update.unclaimed_expirations, update.default), (1, None));
    assert_eq!(update.after.fields().stock, start.fields().stock);
    assert_eq!(
        update.after.accept(OFFER_TICKS, 1, a.owner),
        Err(Error::StaleRequest)
    );
    let repeat = restored(update.after)
        .advance(OFFER_TICKS + 1, Some(a))
        .unwrap();
    assert_eq!((repeat.unclaimed_expirations, repeat.default), (0, None));
    let mut state = repeat.after;
    for _ in 0..8 {
        state = state
            .preview_trade(OFFER_TICKS + 1, Offer::Basic, a.reputation)
            .unwrap()
            .after;
    }
    assert_eq!(state.fields().stock.count(Bandage), 0);
    let first = state.advance(SUPPLY_TICKS, None).unwrap();
    assert_eq!(first.after.fields().stock.count(Bandage), 1);
    assert!(first.after.request().is_none());
    let second = first.after.advance(2 * SUPPLY_TICKS, None).unwrap();
    assert_eq!(second.after.fields().serial, 2);
    assert_eq!(
        second.after.terms().unwrap().player_receives,
        bundle(Bandage, 2)
    );
}

#[test]
fn offline_owner_timeout_is_atomic_once_and_costs_even_with_zero_rations() {
    let a = actor(2, 15);
    let active = fresh(RoadCrew).accept(0, 1, a.owner).unwrap();
    let end = DELIVERY_TICKS;
    assert_eq!(active.advance(0, None).unwrap().after, active);
    let last = restored(active.advance(end - 1, None).unwrap().after);
    assert!(last.preview_delivery(end - 1, 1, a).is_ok());
    assert_eq!(last.preview_delivery(end, 1, a), Err(Error::InvalidTime));
    for wrong in [None, Some(actor(2, 16)), Some(actor(1, 15))] {
        assert_eq!(last.advance(end, wrong), Err(Error::WrongOwner));
    }
    let expired = last.advance(end, Some(a)).unwrap();
    let closed = restored(expired.after);
    assert_eq!(expired.supply.specialty_added, 1);
    assert_eq!(closed.fields().stock.count(Scrap), 11);
    assert_eq!(closed.fields().stock.count(Ration), 0);
    assert_eq!(closed.preview_delivery(end, 1, a), Err(Error::StaleRequest));
    let wary = expired.default.unwrap();
    assert_eq!(wary.owner, a.owner);
    assert_eq!(wary.reputation, Reputation::from_scores(0, -1).unwrap());
    assert_eq!(closed.advance(end, Some(wary)).unwrap().default, None);
    let later = end + COOLDOWN_TICKS;
    let next = closed.advance(later, Some(wary)).unwrap();
    assert_eq!(next.default, None);
    let retry = next.after.accept(later, 2, a.owner).unwrap();
    let (_, neutral) = retry.preview_delivery(later, 2, wary).unwrap();
    assert_eq!(neutral.reputation, Reputation::default());
}

#[test]
fn exact_shortfall_is_locked_across_consumption_and_reload() {
    let a = actor(3, 1);
    for n in [2, 3, CAP] {
        let full = Relief::new(valley(n, 8), 17).unwrap();
        assert_eq!(full.request(), None);
        let first = 17 + u64::from(n - 1) * SUPPLY_TICKS;
        assert_eq!(full.advance(first - 1, None).unwrap().after.request(), None);
        let open = full.advance(first, None).unwrap().after;
        assert_eq!(open.fields().serial, 1);
        assert_eq!(open.terms().unwrap().player_pays, bundle(Drink, 1));
    }
    let active = Relief::new(valley(1, 1), 17)
        .unwrap()
        .accept(17, 1, a.owner)
        .unwrap();
    let now = 17 + SUPPLY_TICKS;
    let update = active.advance(now, None).unwrap();
    let ledger = restored(update.after);
    assert_eq!(update.supply.relief_used, 1);
    assert_eq!(ledger.fields().stock.count(Drink), 0);
    assert_eq!(ledger.terms(), active.terms());
    let (deal, _) = ledger.preview_delivery(now, 1, a).unwrap();
    assert_eq!(deal.terms.player_receives, bundle(Bandage, 1));
    assert_eq!(deal.after.fields().stock, valley(1, 3));
}

#[test]
fn successful_relief_changes_future_trade_supply_and_caravan_exports_are_finite() {
    let a = actor(1, 2);
    let stock = valley(0, 4)
        .supplied(bundle(Plank, CAP))
        .unwrap()
        .supplied(bundle(Berries, 2))
        .unwrap();
    let start = Relief::new(stock, 0).unwrap();
    assert_eq!(
        start.preview_trade(0, Offer::Basic, a.reputation),
        Err(Error::Trade(TradeError::Full(Plank)))
    );
    let active = start.accept(0, 1, a.owner).unwrap();
    let (deal, _) = active.preview_delivery(0, 1, a).unwrap();
    let first = deal.after.advance(SUPPLY_TICKS, None).unwrap();
    assert_eq!(
        first.supply,
        Supply {
            arrivals: 1,
            relief_used: 1,
            specialty_added: 3,
            planks_exported: 4,
            berries_exported: 2,
        }
    );
    assert!(first
        .after
        .preview_trade(SUPPLY_TICKS, Offer::Basic, a.reputation)
        .is_ok());
    let success = deal.after.advance(DELIVERY_TICKS, None).unwrap();
    let missed = active.advance(DELIVERY_TICKS, Some(a)).unwrap();
    assert_eq!(success.supply.relief_used, 2);
    assert_eq!(success.after.fields().stock.count(Bandage), 10);
    assert_eq!(missed.after.fields().stock.count(Bandage), 7);
    assert_eq!(missed.supply.relief_used, 0);
}

#[test]
fn shortages_wait_for_funding_and_caravans_never_reset_high_stocks() {
    for n in 0..=1 {
        let ledger = Relief::new(valley(0, n), 0).unwrap();
        assert!(ledger.request().is_none());
        let due = u64::from(2 - n) * SUPPLY_TICKS;
        assert!(ledger
            .advance(due - 1, None)
            .unwrap()
            .after
            .request()
            .is_none());
        assert!(ledger.advance(due, None).unwrap().after.request().is_some());
    }
    let ledger = Relief::new(valley(1, 0), 0).unwrap();
    let after = ledger.advance(SUPPLY_TICKS, None).unwrap().after;
    assert_eq!(after.terms().unwrap().player_pays, bundle(Drink, 2));
    assert_eq!(after.fields().stock.count(Bandage), 3);
    let plenty = Relief::new(valley(CAP, CAP), 0).unwrap();
    let update = plenty.advance(MAX_TICK, None).unwrap();
    assert_eq!(update.supply.specialty_added, 0);
    assert_eq!(restored(update.after).fields().stock, valley(0, CAP));
}

#[test]
fn custom_stock_can_delay_the_first_cooldown_beyond_the_resident_window() {
    let created = 37;
    let initial = Relief::new(valley(7, 8), created).unwrap();
    let opened = created + 6 * SUPPLY_TICKS;
    let first = restored(initial.advance(opened, None).unwrap().after);
    assert_eq!(first.fields().serial, 1);
    assert_eq!(first.request().unwrap().opened_at, opened);
    let closed = opened + OFFER_TICKS;
    assert!(closed - created >= OFFER_TICKS + DELIVERY_TICKS);
    let waiting = restored(first.advance(closed, None).unwrap().after);
    assert_eq!(waiting.fields().serial, 1);
    assert_eq!(
        waiting.fields().phase,
        Phase::Waiting {
            ready_at: closed + COOLDOWN_TICKS
        }
    );
}

#[test]
fn restore_rejects_invalid_identity_clock_serial_stock_and_claim() {
    let player = actor(4, u32::MAX);
    assert_eq!(Character::new([0; 16], 7), None);
    assert_eq!(Character::new([1; 16], 0), None);
    assert_eq!(player.owner.uuid(), [4; 16]);
    assert_eq!(player.owner.generation(), u32::MAX);
    let open = Relief::new(valley(0, 2), 23).unwrap();
    let fields = open.fields();
    let request = open.request().unwrap();
    assert_eq!(Relief::restore(fields, 22, None), Err(Error::InvalidTime));
    assert_eq!(
        Relief::restore(fields, 23, Some(player.owner)),
        Err(Error::WrongOwner)
    );
    for invalid in [
        Fields {
            serial: 0,
            ..fields
        },
        Fields {
            serial: 2,
            ..fields
        },
        Fields {
            serial: u64::MAX,
            ..fields
        },
        Fields {
            created_at: 24,
            ..fields
        },
        Fields {
            stock: valley(1, 2),
            ..fields
        },
        Fields {
            stock: valley(0, 1),
            ..fields
        },
        Fields {
            tick: 23 + OFFER_TICKS,
            ..fields
        },
        Fields {
            phase: Phase::Waiting { ready_at: u64::MAX },
            ..fields
        },
        Fields {
            phase: Phase::Waiting { ready_at: 23 },
            serial: 0,
            ..fields
        },
        Fields {
            phase: Phase::Waiting {
                ready_at: 23 + COOLDOWN_TICKS,
            },
            stock: valley(3, 2),
            ..fields
        },
    ] {
        assert!(Relief::restore(invalid, MAX_TICK, None).is_err());
    }
    for bad in [
        Request {
            opened_at: 22,
            ..request
        },
        Request {
            opened_at: u64::MAX,
            ..request
        },
        Request {
            quantity: NonZeroU32::MIN,
            ..request
        },
        Request {
            quantity: NonZeroU32::MAX,
            ..request
        },
    ] {
        assert!(Relief::restore(
            Fields {
                phase: Phase::Active(bad),
                ..fields
            },
            23,
            None
        )
        .is_err());
    }
    let claimed = open.accept(23, 1, player.owner).unwrap();
    let fields = claimed.fields();
    assert_eq!(Relief::restore(fields, 23, None), Err(Error::WrongOwner));
    assert_eq!(
        Relief::restore(fields, 23, Some(actor(4, 1).owner)),
        Err(Error::WrongOwner)
    );
    assert!(Relief::restore(
        Fields {
            tick: 23 + DELIVERY_TICKS,
            ..fields
        },
        MAX_TICK,
        Some(player.owner)
    )
    .is_err());
    for accepted_at in [22, 23 + OFFER_TICKS, 24 + OFFER_TICKS, u64::MAX] {
        let bad = Request {
            claim: Some(Claim {
                owner: player.owner,
                accepted_at,
            }),
            ..request
        };
        let fields = Fields {
            tick: 23 + OFFER_TICKS,
            phase: Phase::Active(bad),
            ..fields
        };
        assert!(Relief::restore(fields, MAX_TICK, Some(player.owner)).is_err());
    }
}

#[test]
fn time_bounds_and_huge_gaps_preserve_serial_phase_and_single_default() {
    let player = actor(7, 9);
    assert_eq!(Relief::new(valley(0, 2), u64::MAX), Err(Error::InvalidTime));
    let extreme = Relief::new(valley(0, 2), MAX_TICK).unwrap();
    let claimed = restored(extreme.accept(MAX_TICK, 1, player.owner).unwrap());
    assert_eq!(claimed.deadline(), Some(MAX_TICK + DELIVERY_TICKS));
    assert_eq!(claimed.next_supply(), MAX_TICK + SUPPLY_TICKS);
    assert_eq!(claimed.advance(MAX_TICK - 1, None), Err(Error::InvalidTime));
    assert_eq!(claimed.advance(MAX_TICK + 1, None), Err(Error::InvalidTime));
    let fresh = fresh(ValleyAid);
    let cycles = MAX_TICK / SUPPLY_TICKS;
    let now = cycles * SUPPLY_TICKS;
    let update = fresh.advance(now, None).unwrap();
    assert_eq!(update.supply.arrivals, cycles);
    assert_eq!(update.unclaimed_expirations, cycles);
    assert_eq!(update.after.fields().serial, cycles + 1);
    assert_eq!(restored(update.after).request().unwrap().opened_at, now);
    let active = fresh.accept(0, 1, player.owner).unwrap();
    let from_save = Relief::restore(active.fields(), MAX_TICK, Some(player.owner)).unwrap();
    let update = from_save.advance(MAX_TICK, Some(player)).unwrap();
    assert_eq!(update.default.unwrap().reputation.score(ValleyAid), -1);
    assert_eq!(update.supply.arrivals, cycles);
    assert_eq!(restored(update.after).fields().stock.count(Bandage), 12);
    assert_eq!(
        update
            .after
            .advance(MAX_TICK, Some(player))
            .unwrap()
            .default,
        None
    );
}

#[test]
fn bulk_matches_partitioned_time_across_supply_expiry_and_cooldowns() {
    let a = actor(5, 2);
    let birth = 71;
    let accepted_at = birth + 313;
    let active = Relief::new(valley(1, 1), birth)
        .unwrap()
        .advance(accepted_at, None)
        .unwrap()
        .after
        .accept(accepted_at, 1, a.owner)
        .unwrap();
    let (success, _) = active.preview_delivery(accepted_at, 1, a).unwrap();
    for start in [
        Relief::new(valley(4, 0), birth).unwrap(),
        Relief::new(valley(0, 0), birth).unwrap(),
        Relief::new(valley(1, 0), birth).unwrap(),
        Relief::new(valley(1, 1), birth).unwrap(),
        active,
        success.after,
    ] {
        let mut small = start;
        let mut totals = Supply::default();
        let mut expirations = 0;
        let mut default = None;
        for i in 1..=320 {
            let now = start.fields().tick + i * 137;
            let step = small.advance(now, Some(a)).unwrap();
            small = restored(step.after);
            totals.arrivals += step.supply.arrivals;
            totals.relief_used += step.supply.relief_used;
            totals.specialty_added += step.supply.specialty_added;
            expirations += step.unclaimed_expirations;
            if step.default.is_some() {
                assert!(default.is_none());
                default = step.default;
            }
            let bulk = start.advance(now, Some(a)).unwrap();
            assert_eq!(bulk.after, small);
            assert_eq!(bulk.supply, totals);
            assert_eq!(bulk.unclaimed_expirations, expirations);
            assert_eq!(bulk.default, default);
        }
    }
}
