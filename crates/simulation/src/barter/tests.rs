use super::*;
use exa_model::{
    community::{Faction, Reputation, Stock, StockFields, TradeError},
    item::{ItemInstance, CROWBAR, ITEM_STACK_LIMIT},
    relief::{Character, Error as ReliefError, COOLDOWN_TICKS, SUPPLY_TICKS},
    HOTBAR_SLOTS, INVENTORY_SLOTS,
};

use crate::test_items;

const NOW: u64 = 73;
const BASIC: Choice = Choice::Trade(Offer::Basic);
const TRUSTED: Choice = Choice::Trade(Offer::Trusted);

fn stack(id: &str, quantity: u32) -> InventoryEntry {
    InventoryEntry {
        item_id: id.into(),
        quantity,
        instance: None,
    }
}

fn good(kind: Good, quantity: u32) -> Option<InventoryEntry> {
    Some(stack(kind.item_id(), quantity))
}

fn tool(durability: u32) -> InventoryEntry {
    InventoryEntry {
        instance: Some(ItemInstance {
            uuid: [19; 16],
            durability,
        }),
        ..stack(CROWBAR, 1)
    }
}

struct Visit {
    npc: Relief,
    actor: Standing,
    bag: PlayerInventory,
}

impl Visit {
    fn new(faction: Faction) -> Self {
        Self {
            npc: Relief::new(Stock::new(faction), NOW).unwrap(),
            actor: Standing {
                owner: Character::new([5; 16], 1).unwrap(),
                reputation: Reputation::default(),
            },
            bag: PlayerInventory {
                selected: 8,
                revision: 41,
                ..Default::default()
            },
        }
    }

    fn claim(&mut self) -> Choice {
        let fields = self.npc.fields();
        self.npc = self
            .npc
            .accept(fields.tick, fields.serial, self.actor.owner)
            .unwrap();
        Choice::Deliver {
            serial: fields.serial,
        }
    }

    fn run(&self, choice: Choice) -> Result<Candidate, Error> {
        self.check(
            choice,
            self.npc.fields().tick,
            self.bag.revision,
            test_items(),
        )
    }

    fn check(
        &self,
        choice: Choice,
        now: u64,
        expected_revision: u64,
        items: &ItemRegistry,
    ) -> Result<Candidate, Error> {
        let before = self.bag.clone();
        let request = Request {
            choice,
            expected_revision,
        };
        let preview = request.preview(now, self.npc, self.actor, &self.bag, items);
        let result = request.apply(now, self.npc, self.actor, &self.bag, items);
        assert_eq!(
            preview,
            result.as_ref().map(|c| c.deal.terms).map_err(|e| *e)
        );
        assert_eq!(self.bag, before);
        result
    }

    fn commit(&mut self, candidate: Candidate) {
        self.bag = candidate.inventory;
        self.npc = candidate.deal.after;
        self.actor = candidate.standing;
    }
}

#[test]
fn both_factions_trade_in_slot_order_preserving_unrelated_facts() {
    for faction in Faction::ALL {
        for offer in Offer::ALL {
            let mut visit = Visit::new(faction);
            let choice = Choice::Trade(offer);
            let terms = offer.terms(faction);
            let cost = terms.player_pays.good;
            let price = terms.player_pays.quantity.get();
            let reward = faction.specialty();
            visit.bag.slots[0] = good(cost, 1);
            visit.bag.slots[1] = Some(stack("legacy:exa:plank", 6));
            visit.bag.slots[2] = Some(stack("exa:retired", 3));
            visit.bag.slots[8] = Some(tool(31));
            visit.bag.slots[9] = good(cost, price + 1);
            visit.bag.slots[12] = good(cost, 5);
            visit.bag.slots[35] = good(reward, 10);
            if offer == Offer::Trusted {
                assert_eq!(
                    visit.run(choice),
                    Err(Error::Relief(ReliefError::Trade(TradeError::TrustRequired)))
                );
                visit.actor.reputation = Reputation::from_scores(1, 1).unwrap();
            }

            let mut expected = visit.bag.clone();
            expected.slots[0] = None;
            expected.slots[9] = good(cost, 2);
            expected.slots[35] = good(reward, 11);
            expected.revision += 1;

            let result = visit.run(choice).unwrap();
            assert_eq!(result.inventory, expected);
            assert_eq!(result.standing, visit.actor);
            assert_eq!(result.deal.terms, terms);
            assert_eq!(result.deal.after.request(), visit.npc.request());
            let stock = result.deal.after.fields().stock;
            assert_eq!(stock.count(cost), price);
            assert_eq!(stock.count(reward), 7);
        }
    }
}

#[test]
fn payment_counts_only_matching_loose_items_across_the_carried_slots() {
    let mut visit = Visit::new(Faction::RoadCrew);
    visit.bag.slots[0] = good(Good::Plank, 1);
    visit.bag.slots[3] = Some(stack("legacy:exa:plank", ITEM_STACK_LIMIT));
    visit.bag.slots[12] = good(Good::Plank, 2);
    visit.bag.slots[35] = good(Good::Berries, 4);
    assert_eq!(
        visit.run(BASIC),
        Err(Error::Shortfall {
            required: Offer::Basic.terms(Faction::RoadCrew).player_pays,
            available: 3,
        })
    );
    let delivery = visit.claim();
    assert_eq!(
        visit.run(delivery),
        Err(Error::Shortfall {
            required: visit.npc.terms().unwrap().player_pays,
            available: 0,
        })
    );
}

#[test]
fn full_bag_reuses_freed_slot_and_old_revision_cannot_trade_again() {
    let mut visit = Visit::new(Faction::ValleyAid);
    visit
        .bag
        .slots
        .fill(Some(stack("exa:wood", ITEM_STACK_LIMIT)));
    visit.bag.slots[8] = good(Good::Plank, 4);
    visit.bag.slots[21] = good(Good::Plank, 6);
    assert_eq!(visit.run(BASIC), Err(Error::Inventory(CraftError::NoSpace)));
    visit.bag.slots[8] = good(Good::Plank, 3);
    visit.bag.revision += 1;
    let mut expected = visit.bag.clone();
    expected.slots[8] = good(Good::Bandage, 1);
    expected.revision += 1;
    let result = visit.run(BASIC).unwrap();
    assert_eq!(result.inventory, expected);
    let old = visit.bag.revision;
    visit.commit(result);
    assert_eq!(
        visit.check(BASIC, NOW, old, test_items()),
        Err(Error::Inventory(CraftError::RevisionMismatch))
    );
    assert!(visit.run(BASIC).is_ok());
}

#[test]
fn partial_reward_does_not_spend_items_or_close_the_claim() {
    let mut visit = Visit::new(Faction::RoadCrew);
    let delivery = visit.claim();
    visit
        .bag
        .slots
        .fill(Some(stack("exa:wood", ITEM_STACK_LIMIT)));
    visit.bag.slots[7] = good(Good::Ration, 3);
    visit.bag.slots[8] = good(Good::Scrap, ITEM_STACK_LIMIT - 1);
    assert_eq!(
        visit.run(delivery),
        Err(Error::Inventory(CraftError::NoSpace))
    );

    // Exact payment now frees a slot for the remainder of the same reward.
    visit.bag.slots[7] = good(Good::Ration, 2);
    visit.bag.revision += 1;
    let result = visit.run(delivery).unwrap();
    let mut expected = visit.bag.clone();
    expected.slots[7] = good(Good::Scrap, 1);
    expected.slots[8] = good(Good::Scrap, ITEM_STACK_LIMIT);
    expected.revision += 1;
    assert_eq!(result.inventory, expected);
    assert!(result.deal.after.request().is_none());
    assert_eq!(result.standing.reputation.score(Faction::RoadCrew), 1);
}

#[test]
fn ordinary_trade_respects_posted_and_claimed_rewards_and_npc_capacity() {
    let mut visit = Visit::new(Faction::ValleyAid);
    let stock = |bandages, planks| {
        Stock::from_fields(
            Faction::ValleyAid as u8,
            StockFields {
                bandages,
                planks,
                ..Default::default()
            },
        )
        .unwrap()
    };
    visit.npc = Relief::new(stock(3, 0), NOW).unwrap();
    visit.actor.reputation = Reputation::from_scores(1, 0).unwrap();
    visit.bag.slots[0] = good(Good::Plank, 9);
    visit.bag.slots[1] = good(Good::Berries, 9);
    visit.bag.slots[2] = good(Good::Drink, 2);
    let trade = visit.run(BASIC).unwrap();
    visit.commit(trade);
    for choice in [BASIC, TRUSTED] {
        assert_eq!(visit.run(choice), Err(Error::Relief(ReliefError::Reserved)));
    }
    let delivery = visit.claim();
    for choice in [BASIC, TRUSTED] {
        assert_eq!(visit.run(choice), Err(Error::Relief(ReliefError::Reserved)));
    }
    let result = visit.run(delivery).unwrap();
    assert_eq!(result.deal.after.fields().stock.count(Good::Bandage), 0);

    for (stock, error) in [
        (stock(0, 0), TradeError::Insufficient(Good::Bandage)),
        (stock(8, ITEM_STACK_LIMIT), TradeError::Full(Good::Plank)),
    ] {
        visit.npc = Relief::new(stock, NOW).unwrap();
        assert_eq!(
            visit.run(BASIC),
            Err(Error::Relief(ReliefError::Trade(error)))
        );
    }
}

#[test]
fn aid_exchanges_both_factions_supplies_once_and_only_raises_the_local_score() {
    for (faction, other) in [
        (Faction::ValleyAid, Faction::RoadCrew),
        (Faction::RoadCrew, Faction::ValleyAid),
    ] {
        for score in [-2, 0, 2] {
            let mut visit = Visit::new(faction);
            visit.actor.reputation = Reputation::from_scores(score, score).unwrap();
            let delivery = visit.claim();
            let old = visit.bag.revision;
            visit.bag.slots[5] = good(faction.relief(), 1);
            visit.bag.slots[10] = good(faction.relief(), 5);
            let mut expected = visit.bag.clone();
            // The first free slot precedes the one emptied by the payment.
            expected.slots[0] = good(faction.specialty(), 2);
            expected.slots[5] = None;
            expected.slots[10] = good(faction.relief(), 4);
            expected.revision += 1;
            let result = visit.run(delivery).unwrap();
            assert_eq!(result.inventory, expected);
            assert_eq!(result.deal.terms, visit.npc.terms().unwrap());
            assert_eq!(result.standing.owner, visit.actor.owner);
            let reputation = result.standing.reputation;
            assert_eq!(reputation.score(faction), (score + 1).min(2));
            assert_eq!(reputation.score(other), score);
            let stock = result.deal.after.fields().stock;
            assert_eq!(stock.count(faction.relief()), 2);
            assert_eq!(stock.count(faction.specialty()), 6);
            visit.commit(result);
            assert_eq!(
                visit.check(delivery, NOW, old, test_items()),
                Err(Error::Inventory(CraftError::RevisionMismatch))
            );
            assert_eq!(
                visit.run(delivery),
                Err(Error::Relief(ReliefError::StaleRequest))
            );
        }
    }
}

#[test]
fn only_the_claiming_uuid_and_generation_can_deliver_the_exact_serial() {
    let mut visit = Visit::new(Faction::ValleyAid);
    visit.bag.slots[2] = good(Good::Drink, 4);
    let serial = visit.npc.fields().serial;
    assert_eq!(
        visit.run(Choice::Deliver { serial }),
        Err(Error::Relief(ReliefError::NotClaimed))
    );
    let delivery = visit.claim();
    let original = visit.actor;
    for owner in [Character::new([6; 16], 1), Character::new([5; 16], 2)] {
        visit.actor.owner = owner.unwrap();
        assert_eq!(
            visit.run(delivery),
            Err(Error::Relief(ReliefError::WrongOwner))
        );
    }

    // The successor can claim a fresh notice after the old generation retires.
    let (closed, retired) = visit.npc.preview_death(NOW, serial, original).unwrap();
    assert_eq!(retired.reputation.score(Faction::ValleyAid), -1);
    visit.npc = closed.advance(NOW + COOLDOWN_TICKS, None).unwrap().after;
    let fresh = visit.claim();
    assert_ne!(fresh, delivery);
    assert_eq!(
        visit.run(delivery),
        Err(Error::Relief(ReliefError::StaleRequest))
    );
    let result = visit.run(fresh).unwrap();
    assert_eq!(result.standing.owner.generation(), 2);
    assert_eq!(result.standing.reputation.score(Faction::ValleyAid), 1);
    visit.actor = retired;
    assert_eq!(
        visit.run(fresh),
        Err(Error::Relief(ReliefError::WrongOwner))
    );
}

#[test]
fn caller_advances_clock_and_settles_default_before_actions_at_deadline() {
    let mut visit = Visit::new(Faction::RoadCrew);
    visit.actor.reputation = Reputation::from_scores(2, -2).unwrap();
    visit.bag.slots[0] = good(Good::Ration, 2);
    let delivery = visit.claim();
    let end = visit.npc.deadline().unwrap();
    for choice in [BASIC, delivery] {
        assert_eq!(
            visit.check(choice, end, visit.bag.revision, test_items()),
            Err(Error::Relief(ReliefError::InvalidTime))
        );
    }
    visit.npc = visit.npc.advance(end - 1, Some(visit.actor)).unwrap().after;
    assert!(visit.run(delivery).is_ok()); // discard the candidate
    let expired = visit.npc.advance(end, Some(visit.actor)).unwrap();
    assert_eq!(expired.default, Some(visit.actor)); // lower bound
    visit.npc = expired.after;
    assert_eq!(
        visit.run(delivery),
        Err(Error::Relief(ReliefError::StaleRequest))
    );
    assert!(visit.npc.advance(end, None).unwrap().default.is_none());
}

#[test]
fn growing_shortage_does_not_reprice_the_accepted_one_unit_delivery() {
    let mut visit = Visit::new(Faction::ValleyAid);
    let stock = Stock::from_fields(
        Faction::ValleyAid as u8,
        StockFields {
            drinks: 1,
            bandages: 5,
            ..Default::default()
        },
    )
    .unwrap();
    visit.npc = Relief::new(stock, NOW).unwrap();
    let delivery = visit.claim();
    let posted = visit.npc.terms().unwrap();
    visit.npc = visit
        .npc
        .advance(NOW + SUPPLY_TICKS, Some(visit.actor))
        .unwrap()
        .after;
    assert_eq!(visit.npc.fields().stock.count(Good::Drink), 0);
    visit.bag.slots[0] = good(Good::Drink, 1);
    let result = visit.run(delivery).unwrap();
    assert_eq!(result.deal.terms, posted);
    assert_eq!(result.inventory.slots[0], good(Good::Bandage, 1));
    assert_eq!(result.deal.after.fields().stock.count(Good::Drink), 1);
}

#[test]
fn invalid_bags_and_damaged_or_duplicated_instances_fail_closed() {
    let mut visit = Visit::new(Faction::ValleyAid);
    visit.bag.slots[0] = good(Good::Plank, 3);
    let invalid = Err(Error::Inventory(CraftError::InvalidInventory));
    visit.bag.slots.truncate(INVENTORY_SLOTS - 1);
    assert_eq!(visit.run(BASIC), invalid);
    visit.bag.slots.push(None);
    visit.bag.selected = HOTBAR_SLOTS as u8;
    assert_eq!(visit.run(BASIC), invalid);
    visit.bag.selected = 0;
    for entry in [
        stack("exa:craft/unknown", 1),
        stack("exa:wood", 0),
        stack("exa:wood", ITEM_STACK_LIMIT + 1),
    ] {
        visit.bag.slots[1] = Some(entry);
        assert_eq!(visit.run(BASIC), invalid);
    }
    for (entry, reason) in [
        (stack(CROWBAR, 1), CraftError::InvalidInstance),
        (tool(0), CraftError::InvalidDurability),
        (tool(61), CraftError::InvalidDurability),
        (
            InventoryEntry {
                item_id: Good::Plank.item_id().into(),
                ..tool(1)
            },
            CraftError::InvalidInstance,
        ),
    ] {
        visit.bag.slots[1] = Some(entry);
        assert_eq!(visit.run(BASIC), Err(Error::Inventory(reason)));
    }
    visit.bag.slots[1] = Some(tool(10));
    visit.bag.slots[2] = Some(tool(11));
    assert_eq!(
        visit.run(BASIC),
        Err(Error::Inventory(CraftError::DuplicateUuid))
    );
    visit.bag.slots[2] = None;
    visit.bag.revision = i64::MAX as u64;
    assert_eq!(
        visit.run(BASIC),
        Err(Error::Inventory(CraftError::RevisionExhausted))
    );
}

#[test]
fn a_valid_saved_key_does_not_substitute_for_a_registered_ordinary_reward() {
    let mut visit = Visit::new(Faction::RoadCrew);
    visit.bag.slots[0] = good(Good::Plank, 4);
    visit.bag.slots[1] = good(Good::Ration, 2);
    let delivery = visit.claim();
    let scrap = Good::Scrap.item_id();
    assert!(ItemRegistry::valid_saved_id(scrap));
    let mut rows: Vec<_> = test_items()
        .iter()
        .filter(|row| row.id != scrap)
        .cloned()
        .collect();
    let missing = ItemRegistry::try_from(rows.clone()).unwrap();
    let mut wrong_kind = test_items().get(scrap).unwrap().clone();
    wrong_kind.kind = ItemKind::Tool;
    rows.push(wrong_kind);
    let wrong = ItemRegistry::try_from(rows).unwrap();
    for items in [&missing, &wrong] {
        for choice in [BASIC, delivery] {
            assert_eq!(
                visit.check(choice, NOW, visit.bag.revision, items),
                Err(Error::InvalidGood(Good::Scrap))
            );
        }
    }
}
