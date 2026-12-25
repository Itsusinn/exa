use super::*;
use crate::community::PanelKey;
use exa_model::{
    community::{Faction, Reputation, Stock},
    relief::{Character, Standing},
};
use rmp_serde::{from_slice, to_vec, to_vec_named};
use NoticeState::{Claimed, Posted, Waiting};

mod context;
mod wire;

const AID: u32 = 0x8280_0800;
const CREW: u32 = 0x8380_0800;
const FEET: [f32; 3] = [2.5, 24., 3.5];
const BOTH: [(u32, Faction); 2] = [(AID, Faction::ValleyAid), (CREW, Faction::RoadCrew)];

fn actor(uuid: u8, generation: u32) -> Standing {
    Standing {
        owner: Character::new([uuid; 16], generation).unwrap(),
        reputation: Reputation::default(),
    }
}

fn fresh(faction: Faction, now: u64) -> Relief {
    Relief::new(Stock::new(faction), now).unwrap()
}

fn panel(id: u32, ledger: Relief, viewer: Standing) -> Panel {
    Panel::from_ledger(
        PanelKey {
            id,
            token: 7,
            revision: 2,
        },
        ledger,
        viewer,
    )
    .unwrap()
}

fn resident(id: u32, faction: Faction) -> Resident {
    Resident {
        id,
        faction: faction as u8,
        position: FEET,
        yaw: 0.,
        greeting: false,
    }
}

fn project(id: u32, ledger: Relief) -> Notice {
    let row = Notice::from_ledger(id, ledger).unwrap();
    let fields = ledger.fields();
    assert_eq!(
        (row.created_at, row.tick, row.serial),
        (fields.created_at, fields.tick, fields.serial)
    );
    assert_eq!(row.next_supply, ledger.next_supply());
    for bytes in [to_vec(&row).unwrap(), to_vec_named(&row).unwrap()] {
        assert_eq!(from_slice::<Notice>(&bytes).unwrap(), row);
    }
    row
}

#[test]
fn unclaimed_expires_then_reissues_on_the_next_caravan() {
    for (id, faction) in BOTH {
        let start = fresh(faction, 0);
        let first = project(id, start);
        assert_eq!(first.serial, 1);
        assert_eq!(
            first.state,
            Posted {
                quantity: 2,
                deadline: OFFER_TICKS
            }
        );
        assert_eq!(first.next_supply, SUPPLY_TICKS);
        let last = start.advance(OFFER_TICKS - 1, None).unwrap().after;
        assert_eq!(project(id, last).state, first.state);
        let expiry = last.advance(OFFER_TICKS, None).unwrap();
        assert_eq!(expiry.unclaimed_expirations, 1);
        assert_eq!(expiry.default, None);
        let waiting = project(id, expiry.after);
        assert_eq!(
            waiting.state,
            Waiting {
                ready_at: SUPPLY_TICKS
            }
        );
        let before = expiry.after.advance(SUPPLY_TICKS - 1, None).unwrap().after;
        assert_eq!(
            project(id, before),
            Notice {
                tick: SUPPLY_TICKS - 1,
                ..waiting
            }
        );
        let arrival = before.advance(SUPPLY_TICKS, None).unwrap();
        assert_eq!(arrival.supply.arrivals, 1);
        let next = project(id, arrival.after);
        assert_eq!(next.serial, first.serial + 1);
        assert_eq!(next.next_supply, 2 * SUPPLY_TICKS);
        assert_eq!(
            next.state,
            Posted {
                quantity: 2,
                deadline: SUPPLY_TICKS + OFFER_TICKS
            }
        );
    }
}

#[test]
fn delivery_can_wait_past_ready_and_later_quantity_stays_locked() {
    for (id, faction) in BOTH {
        let visitor = actor(7, 3);
        let start = fresh(faction, 0).accept(0, 1, visitor.owner).unwrap();
        let (deal, latest) = start.preview_delivery(0, 1, visitor).unwrap();
        assert_eq!(deal.terms.player_pays.good, faction.relief());
        assert_eq!(deal.terms.player_receives.good, faction.specialty());
        for tick in [0, COOLDOWN_TICKS, SUPPLY_TICKS - 1] {
            let idle = deal.after.advance(tick, None).unwrap().after;
            let row = project(id, idle);
            assert_eq!(row.serial, 1);
            assert_eq!(
                row.state,
                Waiting {
                    ready_at: COOLDOWN_TICKS
                }
            );
            row.validate_for(
                &resident(id, faction),
                tick,
                Some(&panel(id, idle, latest)),
                None,
            )
            .unwrap();
        }
        let next = deal.after.advance(SUPPLY_TICKS, None).unwrap();
        assert_eq!(next.supply.relief_used, 1);
        assert_eq!(
            project(id, next.after).state,
            Posted {
                quantity: 1,
                deadline: SUPPLY_TICKS + OFFER_TICKS
            }
        );
        let claim = next.after.accept(SUPPLY_TICKS, 2, latest.owner).unwrap();
        let locked = project(id, claim);
        assert_eq!(
            locked.state,
            Claimed {
                quantity: 1,
                deadline: SUPPLY_TICKS + DELIVERY_TICKS
            }
        );
        let later = claim.advance(2 * SUPPLY_TICKS, None).unwrap();
        assert_eq!(later.supply.relief_used, 1);
        let observed = project(id, later.after);
        assert_eq!(observed.state, locked.state);
        assert_eq!(observed.next_supply, 3 * SUPPLY_TICKS);
    }
}

#[test]
fn last_possible_claim_expires_once_then_cools_down() {
    let owner = actor(1, 8);
    for (id, faction) in BOTH {
        let birth = 43;
        let last = birth + OFFER_TICKS - 1;
        let end = last + DELIVERY_TICKS;
        let claim = fresh(faction, birth)
            .advance(last, None)
            .unwrap()
            .after
            .accept(last, 1, owner.owner)
            .unwrap();
        let before = claim.advance(end - 1, None).unwrap().after;
        assert_eq!(
            project(id, before).state,
            Claimed {
                quantity: 2,
                deadline: end
            }
        );
        let expiry = before.advance(end, Some(owner)).unwrap();
        assert_eq!(expiry.default.unwrap().reputation.score(faction), -1);
        let ready_at = end + COOLDOWN_TICKS;
        assert_eq!(project(id, expiry.after).state, Waiting { ready_at });
        let again = expiry.after.advance(ready_at, None).unwrap();
        assert!(again.default.is_none());
        let row = project(id, again.after);
        assert_eq!(row.serial, 2);
        assert_eq!(
            row.state,
            Posted {
                quantity: 2,
                deadline: ready_at + OFFER_TICKS
            }
        );
    }
}

#[test]
fn large_calendar_jump_keeps_exact_serial_and_cycle() {
    let birth = (1 << 53) + 7;
    let cycles = (1_u64 << 40) + 3;
    let now = birth + cycles * SUPPLY_TICKS;
    for (id, faction) in BOTH {
        let update = fresh(faction, birth).advance(now, None).unwrap();
        assert_eq!(update.unclaimed_expirations, cycles);
        assert_eq!(update.supply.arrivals, cycles);
        let row = project(id, update.after);
        assert_eq!(row.serial, cycles + 1);
        assert_eq!(row.next_supply, now + SUPPLY_TICKS);
        assert_eq!(
            row.state,
            Posted {
                quantity: 2,
                deadline: now + OFFER_TICKS
            }
        );
    }
}
