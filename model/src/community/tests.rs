use super::*;
use item::ITEM_STACK_LIMIT as CAP;
use AidOutcome::{Defaulted, Delivered};
use Faction::{RoadCrew, ValleyAid};
use Good::*;
use TradeError::*;

fn amount(n: u32) -> NonZeroU32 {
    NonZeroU32::new(n).unwrap()
}

fn bundle(good: Good, n: u32) -> Bundle {
    Bundle {
        good,
        quantity: amount(n),
    }
}

#[test]
fn stable_factions_roles_and_items() {
    for (id, faction, role, relief, specialty) in [
        (1, ValleyAid, Role::Medic, Drink, Bandage),
        (2, RoadCrew, Role::Mechanic, Ration, Scrap),
    ] {
        assert_eq!(Faction::from_id(id), Some(faction));
        assert_eq!(faction.role(), role);
        assert_eq!(faction.relief(), relief);
        assert_eq!(faction.specialty(), specialty);
        assert_eq!(Stock::new(faction).faction(), faction);
    }
    assert_eq!(
        Good::ALL.map(Good::item_id),
        [
            "exa:plank",
            "exa:berries",
            "exa:drinking_water",
            "exa:ration",
            "exa:bandage",
            "exa:craft/scrap",
        ]
    );
}

#[test]
fn reputation_restore_is_strict_for_both_scores() {
    for raw in i8::MIN..=i8::MAX {
        let valid = (-2..=2).contains(&raw);
        assert_eq!(Reputation::from_scores(raw, 0).is_some(), valid);
        assert_eq!(Reputation::from_scores(0, raw).is_some(), valid);
    }
    for valley in -2..=2 {
        for road in -2..=2 {
            let rep = Reputation::from_scores(valley, road).unwrap();
            assert_eq!(rep.score(ValleyAid), valley);
            assert_eq!(rep.score(RoadCrew), road);
        }
    }
}

#[test]
fn outcomes_are_local_capped_and_recoverable() {
    for (faction, other) in [(ValleyAid, RoadCrew), (RoadCrew, ValleyAid)] {
        let mut rep = Reputation::default();
        assert_eq!(rep.attitude(faction), Attitude::Neutral);
        for (outcome, expected, attitude) in [
            (Defaulted, -1, Attitude::Wary),
            (Defaulted, -2, Attitude::Wary),
            (Defaulted, -2, Attitude::Wary),
            (Delivered, -1, Attitude::Wary),
            (Delivered, 0, Attitude::Neutral),
            (Delivered, 1, Attitude::Trusted),
            (Delivered, 2, Attitude::Trusted),
            (Delivered, 2, Attitude::Trusted),
            (Defaulted, 1, Attitude::Trusted),
            (Defaulted, 0, Attitude::Neutral),
        ] {
            rep = rep.after_aid(faction, outcome);
            assert_eq!(rep.score(faction), expected);
            assert_eq!(rep.attitude(faction), attitude);
            assert_eq!(rep.score(other), 0);
            assert_eq!(rep.attitude(other), Attitude::Neutral);
        }
        assert_eq!(rep, Reputation::default());
    }
}

#[test]
fn raw_stock_rejects_unknown_factions_foreign_goods_and_overflow() {
    for id in 0..=u8::MAX {
        if id != 1 && id != 2 {
            assert_eq!(
                Stock::from_fields(id, StockFields::default()),
                Err(UnknownFaction)
            );
        }
    }
    for faction in Faction::ALL {
        let id = faction as u8;
        let empty = Stock::from_fields(id, StockFields::default()).unwrap();
        for good in Good::ALL {
            let mut fields = StockFields::default();
            *fields.slot(good) = CAP;
            let supported = match faction {
                ValleyAid => matches!(good, Plank | Berries | Drink | Bandage),
                RoadCrew => matches!(good, Plank | Berries | Ration | Scrap),
            };
            if !supported {
                assert_eq!(Stock::from_fields(id, fields), Err(Unsupported(good)));
                assert_eq!(empty.supplied(bundle(good, 1)), Err(Unsupported(good)));
                assert_eq!(empty.consumed(bundle(good, 1)), Err(Unsupported(good)));
                continue;
            }
            let full = Stock::from_fields(id, fields).unwrap();
            assert_eq!(full.fields(), fields);
            assert_eq!(full.count(good), CAP);
            assert_eq!(empty.supplied(bundle(good, CAP)), Ok(full));
            assert_eq!(full.consumed(bundle(good, CAP)), Ok(empty));
            assert_eq!(full.supplied(bundle(good, 1)), Err(Full(good)));
            for n in [CAP + 1, u32::MAX] {
                *fields.slot(good) = n;
                assert_eq!(Stock::from_fields(id, fields), Err(Full(good)));
                assert_eq!(full.supplied(bundle(good, n)), Err(Full(good)));
                assert_eq!(full.consumed(bundle(good, n)), Err(Insufficient(good)));
            }
        }
    }
}

#[test]
fn terms_and_access_follow_only_this_characters_local_attitude() {
    for (faction, other, basic, trusted, output) in [
        (ValleyAid, RoadCrew, 3, 2, Bandage),
        (RoadCrew, ValleyAid, 4, 3, Scrap),
    ] {
        let npc = Stock::new(faction);
        let neutral = Reputation::default();
        let friend = neutral.after_aid(faction, Delivered);
        for rep in [
            neutral,
            neutral.after_aid(faction, Defaulted),
            neutral.after_aid(other, Delivered),
            friend.after_aid(faction, Defaulted),
        ] {
            assert_eq!(npc.preview_trade(Offer::Trusted, rep), Err(TrustRequired));
            assert!(npc.preview_trade(Offer::Basic, rep).is_ok());
        }
        for (offer, payment) in [
            (Offer::Basic, bundle(Plank, basic)),
            (Offer::Trusted, bundle(Berries, trusted)),
        ] {
            let exchange = npc.preview_trade(offer, friend).unwrap();
            assert_eq!(exchange.terms, offer.terms(faction));
            assert_eq!(exchange.terms.player_pays, payment);
            assert_eq!(exchange.terms.player_receives, bundle(output, 1));
            let mut expected = npc.fields();
            *expected.slot(output) -= 1;
            *expected.slot(payment.good) += payment.quantity.get();
            assert_eq!(exchange.stock_after.fields(), expected);
        }
    }
}

#[test]
fn failing_the_second_leg_or_discarding_a_preview_never_debits_live_stock() {
    for faction in Faction::ALL {
        let rep = Reputation::default().after_aid(faction, Delivered);
        for offer in Offer::ALL {
            let payment = offer.terms(faction).player_pays;
            let npc = Stock::new(faction)
                .supplied(bundle(payment.good, CAP - payment.quantity.get() + 1))
                .unwrap();
            let before = npc.fields();
            assert_eq!(npc.preview_trade(offer, rep), Err(Full(payment.good)));
            assert_eq!(npc.fields(), before);
            let npc = npc.consumed(bundle(payment.good, 1)).unwrap();
            let candidate = npc.preview_trade(offer, rep).unwrap();
            assert_eq!(candidate.stock_after.count(payment.good), CAP);
            // Inventory refused the output. A fresh quote still has all stock.
            assert_eq!(npc.preview_trade(offer, rep), Ok(candidate));
            assert_eq!(npc.count(faction.specialty()), 8);
        }
    }
}

#[test]
fn repeated_trades_exhaust_each_npc_and_outputs_never_fund_trade_or_aid() {
    let rep = Reputation::from_scores(1, 1).unwrap();
    for faction in Faction::ALL {
        let mut npc = Stock::new(faction);
        let neighbor = Stock::new(faction);
        for offer in Offer::ALL.into_iter().cycle().take(8) {
            let Exchange { terms, stock_after } = npc.preview_trade(offer, rep).unwrap();
            let output = terms.player_receives;
            assert!(terms.player_pays.quantity > output.quantity);
            for other in Faction::ALL {
                assert_ne!(output.good, other.relief());
                for other_offer in Offer::ALL {
                    assert_ne!(output.good, other_offer.terms(other).player_pays.good);
                }
            }
            npc = stock_after;
        }
        assert_eq!(npc.count(faction.specialty()), 0);
        assert_eq!(neighbor.count(faction.specialty()), 8);
        for offer in Offer::ALL {
            assert_eq!(
                npc.preview_trade(offer, rep),
                Err(Insufficient(faction.specialty()))
            );
        }
        assert_eq!(Stock::from_fields(faction as u8, npc.fields()), Ok(npc));
        assert_eq!(rep, Reputation::from_scores(1, 1).unwrap());
    }
}

#[test]
fn shortages_use_actual_stock_and_reject_unreachable_targets() {
    for faction in Faction::ALL {
        let need = faction.relief();
        let npc = Stock::new(faction);
        let target = bundle(need, 3);
        assert_eq!(npc.shortfall(target), Ok(Some(target)));
        let partial = npc.supplied(bundle(need, 1)).unwrap();
        let missing = partial.shortfall(target).unwrap().unwrap();
        assert_eq!(missing, bundle(need, 2));
        let supplied = partial.supplied(missing).unwrap();
        assert_eq!(supplied.shortfall(target), Ok(None));
        assert_eq!(supplied.shortfall(bundle(need, 2)), Ok(None));
        assert_eq!(supplied.shortfall(bundle(need, CAP + 1)), Err(Full(need)));
    }
    assert_eq!(
        Stock::new(ValleyAid).shortfall(bundle(Ration, 1)),
        Err(Unsupported(Ration))
    );
}

#[test]
fn aid_has_exact_cost_and_finite_rewards_and_shortages_can_recover() {
    for faction in Faction::ALL {
        let need = faction.relief();
        let reward = faction.specialty();
        let npc = Stock::new(faction);
        let exchange = npc.preview_aid(amount(2), amount(3)).unwrap();
        assert_eq!(exchange.terms.player_pays, bundle(need, 2));
        assert_eq!(exchange.terms.player_receives, bundle(reward, 3));
        let after = exchange.stock_after;
        assert_eq!(after.count(need), 2);
        assert_eq!(after.count(reward), 5);
        assert_eq!(
            after.preview_aid(amount(2), amount(6)),
            Err(Insufficient(reward))
        );
        assert_eq!(after.preview_aid(amount(CAP), amount(1)), Err(Full(need)));
        let depleted = after.consumed(bundle(need, 2)).unwrap();
        assert_eq!(depleted.count(need), 0);
        assert_eq!(depleted.supplied(bundle(need, 2)), Ok(after));
        assert_eq!(depleted.supplied(bundle(reward, 3)), Ok(npc));
    }
}
