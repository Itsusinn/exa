//! Fix-only test. Deliberately invalidate a private candidate between the
//! world checks and Fleet's Leave check. No production fault injection.
use super::*;

#[test]
fn fleet_rejects_stale_revision_wrong_seat_and_late_obstacle_before_retiring() {
    let mut w = tests::world();
    let _rx = tests::login(&mut w, 1, [7; 16]);
    let center = [40.5, 7., 30.5];
    let id = tests::car(&mut w, center, 0.);
    tests::board(&mut w, id, 1);
    tests::lethal(&mut w);
    let before = w.frontier_snapshot().unwrap();
    let inventory = w.players[&1].character.inventory.clone();
    for fault in ["Stale", "WrongDriver", "Blocked"] {
        let p = &w.players[&1];
        let (Some(mut plan), 1) = prepare(&w, 1, p).unwrap() else {
            panic!("expected parking and the first remains ID");
        };
        match fault {
            "Stale" => plan.revision -= 1,
            "WrongDriver" => plan.driver = 2,
            _ => plan.actors.push(center),
        }
        let err = retire(&mut w.frontier, &w.terrain, w.clock, p, Some(plan)).unwrap_err();
        assert!(err.to_string().contains(fault), "{err:#}");
        assert_eq!(w.players[&1].life_phase(), LifePhase::Fatal);
        assert_eq!(w.players[&1].character.inventory, inventory);
        assert_eq!(w.frontier_snapshot().unwrap(), before);
        assert_eq!(w.frontier.fleet.driven_by(1).unwrap().id, id);
        assert_eq!(w.frontier.fleet.get(id).unwrap().driver, Some(1));
        assert!(w.survival.columns.is_empty());
        assert_eq!(w.survival.last_id, 0);
        assert!(!w.take_survival_dirty());
    }
    w.end_life(1);
    assert!(w.awaiting_successor(1));
    assert_eq!(w.survival.last_id, 1);
    assert!(w.frontier.fleet.driven_by(1).is_none());
}
