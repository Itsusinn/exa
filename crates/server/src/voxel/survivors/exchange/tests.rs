use super::*;
use crate::voxel::survivors::roster::External;
use crate::voxel::test_fixture::residents::{plan, room};
use exa_model::{
    community::{Faction, Good, Offer},
    item::{ItemInstance, CROWBAR},
    relief::{DELIVERY_TICKS, OFFER_TICKS, SUPPLY_TICKS},
};
use exa_protocol::{FurnitureKind, InventoryEntry};
use exa_simulation::grid::Grid;
use std::collections::BTreeMap;
use wire::{Action, Holder, Phase, Trade};

mod lifecycle;

const SEED: u64 = 12345;
const A: u8 = 7;
const B: u8 = 8;

fn clock(tick: u64) -> WorldClock {
    serde_json::from_value(tick.into()).unwrap()
}

// The same small indoor columns as the C1b tests. All identities, ledgers,
// scores, claims and subsequent revisions go through production Roster APIs.
fn setup(tick: u64) -> (Roster, [Identity; 3]) {
    let lives = BTreeMap::from([A, B].map(|n| ([n; 16], CharacterLife::default())));
    let mut roster = Roster::from_current_lives(SEED, clock(tick), &lives).unwrap();
    let mut terrain = Grid::unknown();
    let targets = [[-2, -2], [-1, -2], [2, -2]].map(|column| {
        let kind = if column[0] > 0 {
            FurnitureKind::Toolbox
        } else {
            FurnitureKind::MedicalCabinet
        };
        let (staged, anchor) = room(column, kind);
        let plan = plan(&terrain, &staged, &anchor);
        let target = plan.candidates()[0].identity();
        roster
            .create(
                &plan,
                target,
                clock(tick),
                External {
                    other_entities: 2,
                    taken: &|_, _| false,
                    occupied: &|_| false,
                },
            )
            .unwrap();
        terrain.blocks.extend(staged.blocks);
        target
    });
    (roster, targets)
}

fn stack(good: Good, quantity: u32) -> InventoryEntry {
    InventoryEntry {
        item_id: good.item_id().into(),
        quantity,
        instance: None,
    }
}

fn count(bag: &PlayerInventory, good: Good) -> u32 {
    bag.iter()
        .filter(|entry| entry.item_id == good.item_id())
        .map(|entry| entry.quantity)
        .sum()
}

fn trade(view: wire::Panel, offer: Trade, revision: u64) -> Action {
    Action::Trade {
        panel: view.key,
        offer,
        expected_inventory_revision: revision,
    }
}

fn accept(view: wire::Panel) -> Action {
    Action::Accept {
        panel: view.key,
        serial: view.serial,
    }
}

fn deliver(view: wire::Panel, revision: u64) -> Action {
    Action::Deliver {
        panel: view.key,
        serial: view.serial,
        expected_inventory_revision: revision,
    }
}

struct Player {
    who: Recipient,
    session: Session,
    bag: PlayerInventory,
}

impl Player {
    fn new(roster: &Roster, n: u8) -> Self {
        let who = Recipient {
            player_id: n.into(),
            owner: Character::new([n; 16], 1).unwrap(),
        };
        Self {
            who,
            session: Session::new(who, roster).unwrap(),
            bag: PlayerInventory::default(),
        }
    }

    fn view(&self) -> wire::Panel {
        self.session.panel(self.who).unwrap()
    }

    fn request(&self, request_id: u64, action: Action) -> wire::Request {
        wire::Request {
            player_id: self.who.player_id,
            generation: self.who.owner.generation(),
            request_id,
            yaw: 0.,
            pitch: 0.,
            action,
        }
    }

    fn send(
        &mut self,
        roster: &mut Roster,
        tick: u64,
        access: Access,
        action: Action,
    ) -> wire::Receipt {
        let next = self
            .session
            .receipt(self.who)
            .map_or(1, |r| r.request_id + 1);
        let req = self.request(next, action);
        let receipt = self
            .session
            .handle(self.who, access, clock(tick), roster, &mut self.bag, req)
            .unwrap()
            .clone();
        assert!(receipt.matches(&req));
        receipt.validate().unwrap();
        assert!(!receipt.message.is_empty());
        assert_eq!(self.session.receipt(self.who), Some(&receipt));
        receipt
    }

    fn open(&mut self, roster: &mut Roster, tick: u64, target: Identity) -> wire::Panel {
        assert!(
            self.send(
                roster,
                tick,
                Access::Granted(target),
                Action::View {
                    id: target.network_id
                }
            )
            .success
        );
        let view = self.view();
        view.validate().unwrap();
        assert_eq!(view.key.id, target.network_id);
        view
    }

    fn refresh(&mut self, roster: &mut Roster, tick: u64, target: Identity) -> wire::Panel {
        self.session
            .refresh(self.who, Access::Granted(target), clock(tick), roster)
            .unwrap()
    }

    // D1b relative identities stay on the preview side. Compare both sides of
    // the actual transfer and the resulting score projection separately.
    fn exchange(
        &mut self,
        roster: &mut Roster,
        tick: u64,
        target: Identity,
        choice: barter::Choice,
    ) {
        let view = self.view();
        let (ledger, actor) = view.preview_at(tick).unwrap();
        let revision = self.bag.revision;
        let terms = barter::Request {
            choice,
            expected_revision: revision,
        }
        .preview(
            tick,
            ledger,
            actor,
            &self.bag,
            crate::items::registry().unwrap(),
        )
        .unwrap();
        let action = match choice {
            barter::Choice::Trade(Offer::Basic) => trade(view, Trade::Basic, revision),
            barter::Choice::Trade(Offer::Trusted) => trade(view, Trade::Trusted, revision),
            barter::Choice::Deliver { serial } => {
                assert_eq!(serial, view.serial);
                deliver(view, revision)
            }
        };
        let before = self.bag.clone();
        let result = self.send(roster, tick, Access::Granted(target), action);
        assert!(result.success, "{result:?}");
        let fresh = self.view();
        assert_ne!(view.key.token, fresh.key.token);
        assert_eq!(fresh.key.revision, view.key.revision + 1);
        assert_eq!(self.bag.revision, revision + 1);
        let real = roster
            .panel(clock(tick), target.network_id, self.who.owner)
            .unwrap();
        assert_eq!(real.actor.owner, self.who.owner);
        assert_eq!(
            wire::Panel::from_ledger(fresh.key, real.ledger, real.actor).unwrap(),
            fresh
        );
        let old = ledger.fields().stock;
        let new = real.ledger.fields().stock;
        for good in Good::ALL {
            let quantity = |b: exa_model::community::Bundle| {
                if b.good == good {
                    i64::from(b.quantity.get())
                } else {
                    0
                }
            };
            let paid = quantity(terms.player_pays) - quantity(terms.player_receives);
            assert_eq!(
                i64::from(count(&before, good)) - i64::from(count(&self.bag, good)),
                paid
            );
            assert_eq!(
                i64::from(new.count(good)) - i64::from(old.count(good)),
                paid
            );
        }
    }
}

#[test]
fn both_factions_use_previewed_terms_and_earn_only_their_own_discount() {
    for (index, faction) in [(0, Faction::ValleyAid), (2, Faction::RoadCrew)] {
        let (mut roster, targets) = setup(0);
        let target = targets[index];
        assert_eq!(target.faction, faction);
        let access = Access::Granted(target);
        let mut p = Player::new(&roster, A);
        let tool = InventoryEntry {
            item_id: CROWBAR.into(),
            quantity: 1,
            instance: Some(ItemInstance {
                uuid: [19; 16],
                durability: 31,
            }),
        };
        p.bag.slots[0] = Some(stack(Good::Plank, 1));
        p.bag.slots[9] = Some(stack(Good::Plank, 5));
        p.bag.slots[3] = Some(stack(Good::Berries, 4));
        p.bag.slots[7] = Some(stack(faction.relief(), 2));
        p.bag.slots[8] = Some(tool.clone());
        p.bag.selected = 8;
        let view = p.open(&mut roster, 0, target);
        let initial = p.bag.clone();
        let locked = p.send(&mut roster, 0, access, trade(view, Trade::Trusted, 0));
        assert!(
            !locked.success && locked.message.contains("信任"),
            "Trust requirement did not reject the trade"
        );
        assert_eq!(initial, p.bag);
        assert_eq!(view, p.view());

        p.exchange(&mut roster, 1, target, barter::Choice::Trade(Offer::Basic));
        assert_eq!(p.bag.slots[0], Some(stack(faction.specialty(), 1)));
        assert_eq!(
            p.bag.slots[9],
            Some(stack(Good::Plank, if index == 0 { 3 } else { 2 }))
        );
        let before = p.bag.clone();
        assert!(p.send(&mut roster, 2, access, accept(p.view())).success);
        assert_eq!(p.bag, before);
        let claimed = p.view();
        assert!(matches!(
            claimed.phase,
            Phase::Active {
                holder: Holder::Mine { .. },
                ..
            }
        ));
        p.exchange(
            &mut roster,
            3,
            target,
            barter::Choice::Deliver {
                serial: claimed.serial,
            },
        );
        let scores = p.view().scores;
        assert_eq!(
            (scores.valley_aid, scores.road_crew),
            if index == 0 { (1, 0) } else { (0, 1) }
        );
        p.exchange(
            &mut roster,
            4,
            target,
            barter::Choice::Trade(Offer::Trusted),
        );
        assert_eq!(p.view().scores, scores);
        assert_eq!(count(&p.bag, faction.specialty()), 4);
        assert_eq!(p.bag.selected, 8);
        assert_eq!(p.bag.slots[8], Some(tool));
        let mut other = Player::new(&roster, B);
        let neutral = other.open(&mut roster, 4, target);
        assert_eq!(neutral.stock, p.view().stock);
        assert_eq!(
            (neutral.scores.valley_aid, neutral.scores.road_crew),
            (0, 0)
        );
        assert!(
            !other
                .send(&mut roster, 4, access, trade(neutral, Trade::Trusted, 0))
                .success
        );
    }
}

#[test]
fn full_bag_delivery_requires_complete_reward_and_preserves_claim_on_failure() {
    let (mut roster, [medic, ..]) = setup(0);
    let mut p = Player::new(&roster, A);
    let access = Access::Granted(medic);
    p.bag.slots.fill(Some(stack(Good::Plank, 1)));
    p.bag.slots[5] = Some(stack(Good::Drink, 3));
    p.bag.slots[7] = Some(stack(Good::Bandage, 63));
    let posted = p.open(&mut roster, 0, medic);
    assert!(p.send(&mut roster, 0, access, accept(posted)).success);
    let mine = p.view();
    let before = p.bag.clone();
    let failed = p.send(&mut roster, 0, access, deliver(mine, 0));
    assert!(
        !failed.success && failed.message.contains("空间"),
        "Delivery did not report insufficient space"
    );
    assert_eq!(p.bag, before);
    assert_eq!(p.view(), mine);
    assert_eq!(
        roster.pending(p.who.owner).collect::<Vec<_>>(),
        [medic.network_id]
    );
    p.bag.slots[5] = Some(stack(Good::Drink, 2));
    p.bag.revision += 1;
    let mismatch = p.send(&mut roster, 0, access, deliver(mine, 0));
    assert!(
        !mismatch.success && mismatch.message.contains("背包已变化"),
        "Missing stale delivery inventory rejection"
    );
    assert_eq!(p.view(), mine);
    p.exchange(
        &mut roster,
        0,
        medic,
        barter::Choice::Deliver {
            serial: mine.serial,
        },
    );
    assert_eq!(p.bag.slots[5], Some(stack(Good::Bandage, 1)));
    assert_eq!(p.bag.slots[7], Some(stack(Good::Bandage, 64)));
    assert_eq!(roster.pending(p.who.owner).count(), 0);
}

#[test]
fn delivery_checks_the_claim_before_the_bag_and_requires_a_new_id_after_either_failure() {
    let (mut roster, [medic, ..]) = setup(0);
    let access = Access::Granted(medic);
    let mut p = Player::new(&roster, A);
    p.bag.slots[0] = Some(stack(Good::Drink, 2));
    let posted = p.open(&mut roster, 0, medic);
    assert!(p.send(&mut roster, 0, access, accept(posted)).success);
    let mine = p.view();
    let before = p.bag.clone();
    let ledger = roster
        .panel(clock(0), medic.network_id, p.who.owner)
        .unwrap();
    for (serial, reason) in [
        (mine.serial + 1, "委托已失效"),
        (mine.serial, "背包已变化，请重新确认"),
    ] {
        let action = Action::Deliver {
            panel: mine.key,
            serial,
            expected_inventory_revision: before.revision + 1,
        };
        let failed = p.send(&mut roster, 0, access, action);
        assert!(!failed.success);
        assert_eq!(failed.message, reason);
        let replay = p.request(failed.request_id, deliver(mine, before.revision));
        assert!(p
            .session
            .handle(p.who, access, clock(0), &mut roster, &mut p.bag, replay)
            .is_none());
        assert_eq!(p.session.receipt(p.who), Some(&failed));
        assert_eq!(p.view(), mine);
        assert_eq!(p.bag, before);
        assert_eq!(
            roster
                .panel(clock(0), medic.network_id, p.who.owner)
                .unwrap(),
            ledger
        );
        assert_eq!(
            roster.pending(p.who.owner).collect::<Vec<_>>(),
            [medic.network_id]
        );
    }
    p.exchange(
        &mut roster,
        0,
        medic,
        barter::Choice::Deliver {
            serial: mine.serial,
        },
    );
    assert_eq!(p.view().scores.valley_aid, 1);
    assert_eq!(roster.pending(p.who.owner).count(), 0);
}

#[test]
fn two_sessions_contest_one_claim_and_cannot_deliver_twice() {
    let (mut roster, [medic, ..]) = setup(0);
    let access = Access::Granted(medic);
    let mut a = Player::new(&roster, A);
    let mut b = Player::new(&roster, B);
    a.bag.slots[1] = Some(stack(Good::Drink, 2));
    b.bag.slots[1] = Some(stack(Good::Drink, 2));
    let a_posted = a.open(&mut roster, 0, medic);
    let b_posted = b.open(&mut roster, 0, medic);
    assert_ne!(a_posted.key.token, b_posted.key.token);
    assert!(a.send(&mut roster, 0, access, accept(a_posted)).success);
    let lost = b.send(&mut roster, 0, access, accept(b_posted));
    assert!(!lost.success && lost.message == STALE);
    assert!(matches!(
        b.view().phase,
        Phase::Active {
            holder: Holder::Other { .. },
            ..
        }
    ));
    let before = b.bag.clone();
    let wrong = b.send(&mut roster, 0, access, deliver(b.view(), 0));
    assert!(
        !wrong.success && wrong.message.contains("他人"),
        "Missing competing claimant rejection"
    );
    assert_eq!(b.bag, before);
    let mine = a.view();
    let retry = a.request(3, deliver(mine, 0));
    a.exchange(
        &mut roster,
        0,
        medic,
        barter::Choice::Deliver {
            serial: mine.serial,
        },
    );
    let paid = a.bag.clone();
    assert!(a
        .session
        .handle(a.who, access, clock(0), &mut roster, &mut a.bag, retry)
        .is_none());
    assert!(!a.send(&mut roster, 0, access, deliver(mine, 1)).success);
    assert!(!a.send(&mut roster, 0, access, deliver(a.view(), 1)).success);
    assert_eq!(paid, a.bag);
    assert_eq!(a.view().scores.valley_aid, 1);
    let fresh = b.refresh(&mut roster, 0, medic);
    assert_eq!(fresh.scores.valley_aid, 0);
    assert_eq!(fresh.stock, a.view().stock);
}

#[test]
fn last_reserved_units_cannot_be_bought_by_another_player() {
    let (mut roster, [medic, ..]) = setup(0);
    let mut a = Player::new(&roster, A);
    let mut b = Player::new(&roster, B);
    let posted = a.open(&mut roster, 0, medic);
    assert!(
        a.send(&mut roster, 0, Access::Granted(medic), accept(posted))
            .success
    );
    b.bag.slots[0] = Some(stack(Good::Plank, 21));
    b.open(&mut roster, 0, medic);
    for _ in 0..6 {
        b.exchange(&mut roster, 0, medic, barter::Choice::Trade(Offer::Basic));
    }
    let previous = b.view();
    let before = b.bag.clone();
    let refused = b.send(
        &mut roster,
        0,
        Access::Granted(medic),
        trade(previous, Trade::Basic, 6),
    );
    assert!(
        !refused.success && refused.message.contains("预留"),
        "Missing reserved stock rejection"
    );
    assert_eq!(b.bag, before);
    assert_eq!(b.view(), previous);
    assert_eq!(previous.stock.bandages, 2);
}
