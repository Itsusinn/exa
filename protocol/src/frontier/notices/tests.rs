use super::*;
use crate::{
    community::{NoticeState, Panel, PanelKey, Resident, Tracking},
    frontier::private::{TrackingPage, TRACKING_PAGE_SIZE},
    WorldClock, CHUNK_EDGE, VIEW_RADIUS, WORLD_LIMIT,
};
use exa_model::{
    community::{
        Faction::{self, RoadCrew, ValleyAid},
        Reputation, Stock,
    },
    relief::{Character, Relief, Standing, DELIVERY_TICKS, OFFER_TICKS, SUPPLY_TICKS},
};
use rmp_serde::{from_slice, to_vec, to_vec_named};

mod context;
mod encoding;

const NOW: u64 = (1 << 53) + 1;
const CENTER: [f32; 3] = [2., 24., 2.];

fn clock(tick: u64) -> WorldClock {
    from_slice(&to_vec(&tick).unwrap()).unwrap()
}

fn resident(faction: Faction, x: i32, z: i32) -> Resident {
    let [cx, cz] = [x, z].map(|v| (v + WORLD_LIMIT / CHUNK_EDGE) as u32);
    let prefix = match faction {
        ValleyAid => 0x8200_0000,
        RoadCrew => 0x8300_0000,
    };
    Resident {
        id: prefix | (cx << 12) | cz,
        faction: faction as u8,
        position: [
            (x * CHUNK_EDGE + 2 * faction as i32) as f32,
            24.,
            (z * CHUNK_EDGE + 2) as f32,
        ],
        yaw: 0.,
        greeting: false,
    }
}

fn scene(residents: &[Resident]) -> PublicScene {
    let scene = PublicScene::new(vec![], residents.to_vec()).unwrap();
    scene.validate_for(CENTER, &[]).unwrap();
    scene
}

fn viewer(uuid: u8, generation: u32) -> Standing {
    Standing {
        owner: Character::new([uuid; 16], generation).unwrap(),
        reputation: Reputation::default(),
    }
}

fn posted(npc: Resident, tick: u64) -> Relief {
    let faction = Faction::from_id(npc.faction).unwrap();
    Relief::new(Stock::new(faction), tick).unwrap()
}

fn claim(npc: Resident, me: Standing) -> Relief {
    posted(npc, NOW).accept(NOW, 1, me.owner).unwrap()
}

fn project(entries: &[(Resident, Relief)]) -> Notices {
    let rows = entries
        .iter()
        .map(|(npc, ledger)| Notice::from_ledger(npc.id, *ledger).unwrap())
        .collect();
    Notices::new(rows).unwrap()
}

fn panel(npc: Resident, ledger: Relief, me: Standing) -> Selection {
    let key = PanelKey {
        id: npc.id,
        token: 7,
        revision: 2,
    };
    Selection::Resident(Panel::from_ledger(key, ledger, me).unwrap())
}

fn hint(npc: Resident, ledger: Relief, me: Standing) -> Tracking {
    Tracking::from_ledger(npc.id, npc.position, ledger, me.owner).unwrap()
}

fn snapshot(player_id: u32, me: Standing, tick: u64, rows: Vec<Tracking>) -> PrivateSnapshot {
    PrivateSnapshot {
        player_id,
        generation: me.owner.generation(),
        elapsed_ticks: tick,
        scores: me.into(),
        tracking: TrackingPage {
            total: rows.len() as u32,
            rows,
            ..Default::default()
        },
        selection: None,
        receipt: None,
        vehicle_result: None,
    }
}

fn roundtrip(notices: &Notices) -> Notices {
    let bytes = to_vec(notices).unwrap();
    assert_eq!(bytes, to_vec(notices.rows()).unwrap());
    let decoded: Notices = from_slice(&bytes).unwrap();
    assert_eq!(&decoded, notices);
    assert_eq!(
        &from_slice::<Notices>(&to_vec_named(notices).unwrap()).unwrap(),
        notices
    );
    decoded
}

#[test]
fn empty_still_checks_the_calendar_and_private_stream() {
    let scene = scene(&[]);
    let empty = roundtrip(&Notices::new(vec![]).unwrap());
    assert_eq!(to_vec(&empty).unwrap(), [0x90]);
    assert!(empty.get(0).is_none());
    for tick in [0, NOW, i64::MAX as u64] {
        let now = clock(tick).elapsed_ticks();
        empty.validate_for(&scene, CENTER, now, None).unwrap();
        let private = snapshot(1, viewer(1, 3), now, vec![]);
        empty
            .validate_for(&scene, CENTER, now, Some(&private))
            .unwrap();
        assert_eq!(
            empty.validate_for(&scene, CENTER, now ^ 1, Some(&private)),
            Err(Error::Clock)
        );
    }
    for tick in [i64::MAX as u64 + 1, u64::MAX] {
        assert_eq!(
            empty.validate_for(&scene, CENTER, clock(tick).elapsed_ticks(), None),
            Err(Error::Clock)
        );
    }
}

#[test]
fn complete_in_order_and_same_tick_even_without_private_data() {
    let a = resident(ValleyAid, -1, 0);
    let b = resident(ValleyAid, 0, 0);
    let c = resident(RoadCrew, 0, 0);
    let me = viewer(1, 2);
    let waiting = posted(c, NOW - OFFER_TICKS)
        .advance(NOW, None)
        .unwrap()
        .after;
    let entries = [(a, posted(a, NOW)), (b, claim(b, me)), (c, waiting)];
    let notices = roundtrip(&project(&entries));
    let full = scene(&[a, b, c]);
    let now = clock(NOW).elapsed_ticks();
    notices.validate_for(&full, CENTER, now, None).unwrap();
    assert!(matches!(
        notices.get(a.id).unwrap().state,
        NoticeState::Posted { .. }
    ));
    assert!(matches!(
        notices.get(b.id).unwrap().state,
        NoticeState::Claimed { .. }
    ));
    assert!(matches!(
        notices.get(c.id).unwrap().state,
        NoticeState::Waiting { .. }
    ));
    assert_eq!(notices.get(a.id + 1), None);
    for tick in [now - 1, now + 1] {
        assert_eq!(
            notices.validate_for(&full, CENTER, tick, None),
            Err(Error::Clock)
        );
    }
    let subset = scene(&[a, c]);
    let missing = project(&[entries[0], entries[2]]);
    let wrong = project(&[entries[1], entries[2]]);
    for (rows, residents) in [(&missing, &full), (&notices, &subset), (&wrong, &subset)] {
        assert_eq!(
            rows.validate_for(residents, CENTER, now, None),
            Err(Error::ResidentMismatch)
        );
    }
}

#[test]
fn last_claim_tick_and_exclusive_delivery_deadline_for_both_factions() {
    let me = viewer(9, 2);
    for faction in Faction::ALL {
        let npc = resident(faction, 0, 0);
        let public = scene(&[npc]);
        let offer = posted(npc, NOW);
        let last = NOW + OFFER_TICKS - 1;
        let due = last + DELIVERY_TICKS;
        let open = offer.advance(last, None).unwrap().after;
        let taken = open.accept(last, 1, me.owner).unwrap();
        assert!(taken.accept(last, 1, viewer(8, 3).owner).is_err());
        let mut world = clock(last);
        let mut private = snapshot(5, me, last, vec![hint(npc, taken, me)]);
        private.selection = Some(panel(npc, taken, me));
        let claimed = roundtrip(&project(&[(npc, taken)]));
        claimed
            .validate_for(&public, CENTER, world.elapsed_ticks(), Some(&private))
            .unwrap();
        assert!(project(&[(npc, open)])
            .validate_for(&public, CENTER, last, Some(&private))
            .is_err());

        world.advance_tick();
        let expired = open.advance(world.elapsed_ticks(), None).unwrap().after;
        assert!(expired.accept(world.elapsed_ticks(), 1, me.owner).is_err());
        let before = taken.advance(due - 1, None).unwrap().after;
        let active = roundtrip(&project(&[(npc, before)]));
        assert_eq!(
            active.rows()[0].state,
            NoticeState::Claimed {
                quantity: 2,
                deadline: due
            }
        );
        active.validate_for(&public, CENTER, due - 1, None).unwrap();
        let update = before.advance(due, Some(me)).unwrap();
        let latest = update.default.unwrap();
        let settled = roundtrip(&project(&[(npc, update.after)]));
        assert!(matches!(
            settled.rows()[0].state,
            NoticeState::Waiting { .. }
        ));
        let mut current = snapshot(5, latest, due, vec![]);
        current.selection = Some(panel(npc, update.after, latest));
        settled
            .validate_for(&public, CENTER, due, Some(&current))
            .unwrap();
        assert_eq!(
            active.validate_for(&public, CENTER, due, Some(&current)),
            Err(Error::Clock)
        );
        assert!(Tracking::from_ledger(npc.id, npc.position, update.after, me.owner).is_err());
    }
}
