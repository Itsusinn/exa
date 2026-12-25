use super::*;
use exa_protocol::{frontier::private::PageRequest, SurvivalSnapshot};
use exa_simulation::DT;

fn action() -> PlayerInput {
    PlayerInput {
        forward: 1.,
        attack: true,
        pickup: true,
        ..Default::default()
    }
}

#[test]
fn seat_reply_frame_neither_spends_a_click_nor_banks_time() {
    let mut host = Host::default();
    host.enter(Destination::Demo);
    let start = host.frame().world.body;
    let old = host.scope;
    host.tick(0., Some((old, action())));
    // Simulate seat waiting cleared during receive. Session tests cover actual tickets.
    host.advance(host.boundary(), true, 1., Some((old, action())));
    assert!(!host.attack && !host.pickup);
    assert_ne!(host.scope, old);
    host.tick(DT * 0.5, Some((host.scope, action())));
    assert_eq!(host.frame().world.body, start);
    assert_eq!(host.frame().render_position, start.position);
}

#[test]
fn death_successor_and_batched_life_change_expire_actions_and_ui() {
    let mut host = Host::default();
    host.enter(Destination::Demo);
    host.session.model.survival = Some(Box::new(SurvivalSnapshot {
        life: CharacterLife::default(),
        death_cause: None,
        craft: None,
        utility: None,
        needs: Default::default(),
        remains: vec![],
    }));
    let start = host.frame().world.body;
    for (generation, dead) in [(1, true), (2, false), (3, false)] {
        let before = host.boundary();
        let old = host.scope;
        host.tick(0., Some((old, action())));
        host.events.page = Some(PageRequest {
            player_id: 1,
            generation: before.life.unwrap().generation,
            request_id: 1,
            after: None,
        });
        host.session.model.survival.as_mut().unwrap().life = CharacterLife {
            generation,
            died_at: dead.then(Default::default),
        };
        host.advance(before, false, DT, Some((old, action())));
        assert_ne!(host.scope, old);
        assert!(!host.attack && !host.pickup);
        assert_eq!(host.take_frontier_events(), FrontierEvents::default());
        if dead {
            host.tick(1., Some((host.scope, action())));
            assert!(!host.attack && !host.pickup);
        }
        assert_eq!(host.frame().world.body, start);
    }
}
