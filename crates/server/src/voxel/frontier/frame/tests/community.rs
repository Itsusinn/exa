use super::*;
use exa_model::{community::Faction, relief::DELIVERY_TICKS};
use exa_protocol::community::{Action, Holder, NoticeState, Panel, Phase, Request};

const CLINIC: u32 = 0x827e_c7f6;
const WEST: u32 = 0x837e_c7fc;

fn command(w: &mut VoxelWorld, action: Action) -> Request {
    let p = &w.players[&1];
    let req = Request {
        player_id: 1,
        generation: p.character.life.generation,
        request_id: w.community_receipt(1).map_or(1, |r| r.request_id + 1),
        yaw: p.character.yaw,
        pitch: p.character.pitch,
        action,
    };
    w.community_command(1, req);
    let receipt = w.community_receipt(1).unwrap();
    assert!(
        receipt.matches(&req) && receipt.success,
        "{req:?} -> {receipt:?}"
    );
    req
}

// Same generated sites and approach as dialogue/settlement. Stage the
// visitor on the other patrol endpoint and the observer on the roof.
fn accept(w: &mut VoxelWorld, id: u32) -> Request {
    let facts = w
        .frontier
        .roster
        .as_ref()
        .unwrap()
        .patrol(id)
        .unwrap()
        .facts();
    let [x, y, z] = facts.end;
    let feet = [x as f32 + 0.5, y as f32, z as f32 + 0.5];
    let [i, _, k] = facts.start;
    let roof = terrain::standing_position(&w.terrain, i, k).unwrap();
    put(w, 2, roof);
    put(w, 1, feet);
    let p = w.players.get_mut(&1).unwrap();
    p.character.yaw = (facts.position[0] - feet[0]).atan2(feet[2] - facts.position[2]);
    p.character.pitch = 0.;
    command(w, Action::View { id });
    let panel = w.community_panel(1).unwrap();
    command(
        w,
        Action::Accept {
            panel: panel.key,
            serial: panel.serial,
        },
    )
}

fn selected(frame: &FrontierSnapshot) -> &Panel {
    let Some(Selection::Resident(panel)) = &private(frame).selection else {
        panic!("expected a resident selection")
    };
    assert_eq!(panel.tick, frame.clock.elapsed_ticks());
    assert_eq!(panel.scores, private(frame).scores);
    panel
}

fn town() -> (VoxelWorld, [Peer; 2]) {
    let mut w = VoxelWorld::new(SEED).unwrap();
    w.mode = GameMode::Survival;
    w.tick = 41;
    let peers = [1, 2].map(|id| login(&mut w, id));
    for home in [[-20, -10], [-20, -4]] {
        w.ensure_column(home).unwrap();
    }
    w.npcs.clear();
    (w, peers)
}

#[test]
fn shared_notices_and_distinct_claims_across_panel_refresh_and_default() {
    let (mut w, mut peers) = town();
    // Preload the two relief items. Payment and standing go through the
    // same inventory and resident transaction as a normal delivery.
    w.players.get_mut(&1).unwrap().character.inventory.slots[11] = Some(InventoryEntry {
        item_id: Faction::ValleyAid.relief().item_id().into(),
        quantity: 2,
        instance: None,
    });
    accept(&mut w, CLINIC);
    let panel = w.community_panel(1).unwrap();
    let revision = w.players[&1].character.inventory.revision;
    command(
        &mut w,
        Action::Deliver {
            panel: panel.key,
            serial: panel.serial,
            expected_inventory_revision: revision,
        },
    );
    assert_eq!(w.players[&1].character.inventory.revision, revision + 1);
    let claim = accept(&mut w, WEST);
    for observer_first in [true, false] {
        let snapshots = step(&mut w, &mut peers);
        let before = w.frontier_snapshot().unwrap().roster;
        let [owner, other] = compare(&mut w, &snapshots, observer_first);
        observer(&other);
        assert!(owner.scene.resident(WEST).unwrap().greeting);
        let panel = selected(&owner);
        assert_eq!(panel.key.id, WEST);
        assert!(matches!(
            panel.phase,
            Phase::Active {
                holder: Holder::Mine { .. },
                ..
            }
        ));
        let view = private(&owner);
        assert_eq!((view.scores.valley_aid, view.scores.road_crew), (1, 0));
        assert!(view.receipt.as_ref().unwrap().matches(&claim));
        assert_eq!(view.tracking.total, 1);
        assert_eq!(view.tracking.rows[0].id, WEST);
        assert!(matches!(
            owner.notices.get(WEST).unwrap().state,
            NoticeState::Claimed { .. }
        ));
        let after = w.frontier_snapshot().unwrap().roster;
        assert_eq!(before.scores, after.scores);
        // A refresh can materialize the ledger tick, but cannot settle a
        // second payment, change stock or issue another revision.
        let mut expected = before;
        for row in &mut expected.residents {
            if row.patrol.identity.network_id == WEST {
                row.tick = w.clock.elapsed_ticks();
            }
        }
        assert_eq!(after, expected);
    }

    // Advance only the fixture calendar to the last pre-deadline step.
    // The next real tick settles the claim before either viewer reads it.
    while w.clock.elapsed_ticks() < DELIVERY_TICKS - 1 {
        w.advance_calendar().unwrap();
    }
    w.restart_inline_after_skip();
    let snapshots = step(&mut w, &mut peers);
    let [owner, other] = compare(&mut w, &snapshots, true);
    observer(&other);
    let panel = selected(&owner);
    assert_eq!(panel.scores.road_crew, -1);
    assert_eq!(private(&owner).tracking.total, 0);
    assert!(!matches!(
        owner.notices.get(WEST).unwrap().state,
        NoticeState::Claimed { .. }
    ));
}

#[test]
fn same_public_bytes_cover_both_factions_without_an_open_panel() {
    let (mut w, mut peers) = town();
    accept(&mut w, CLINIC);
    for (id, x) in [(1, -280.), (2, -278.)] {
        put(&mut w, id, [x, 38., -104.]);
    }
    let snapshots = step(&mut w, &mut peers);
    let [owner, other] = compare(&mut w, &snapshots, false);
    assert_eq!((owner.tick, owner.clock.elapsed_ticks()), (42, 1));
    observer(&other);
    let rows = owner.scene.residents();
    assert_eq!(
        rows.iter().map(|r| (r.id, r.faction)).collect::<Vec<_>>(),
        [
            (CLINIC, Faction::ValleyAid as u8),
            (WEST, Faction::RoadCrew as u8)
        ]
    );
    let notices = owner.notices.rows();
    assert_eq!(notices.len(), 2);
    assert!(matches!(notices[0].state, NoticeState::Claimed { .. }));
    assert!(matches!(notices[1].state, NoticeState::Posted { .. }));
    assert!(private(&owner).selection.is_none());
    assert!(private(&owner).receipt.is_some());
    assert_eq!(private(&owner).tracking.rows[0].id, CLINIC);
}

#[test]
fn bad_sources_fail_before_the_open_panel_is_refreshed() {
    let (mut w, mut peers) = town();
    accept(&mut w, CLINIC);
    let who = w.community_recipient(1).unwrap();
    let stored = |w: &VoxelWorld| {
        w.players[&1]
            .actions
            .dialogue
            .as_ref()
            .unwrap()
            .panel(who)
            .unwrap()
    };
    let [a, b] = step(&mut w, &mut peers);
    let original = stored(&w);
    // The queued frame already refreshed the panel. Prepare the next
    // calendar step without refreshing it before the invalid projections.
    w.advance_calendar().unwrap();
    assert!(w.frontier_frame(1, &b).is_err());
    let mut wrong = a.clone();
    wrong.actors.iter_mut().find(|p| p.id == 2).unwrap().yaw += 0.1;
    assert!(w.frontier_frame(1, &wrong).is_err());
    let roster = w.frontier.roster.take();
    assert!(w.frontier_frame(1, &a).is_err());
    w.frontier.roster = roster;
    let clock = w.clock;
    w.clock.advance_tick();
    assert!(w
        .frontier_frame(1, &a)
        .unwrap_err()
        .to_string()
        .contains("InvalidClock"));
    w.clock = clock;
    assert_eq!(stored(&w), original);
    assert!(peers.iter().all(Peer::is_empty));
    let valid = roundtrip(&mut w, 1, &a);
    assert_eq!(selected(&valid).tick, original.tick + 1);
}
