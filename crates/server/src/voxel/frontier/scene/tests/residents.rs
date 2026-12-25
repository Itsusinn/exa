use super::*;
use crate::entity_data::{EntityData, DATA_VERSION};
use exa_model::{community::Faction, relief::Character};
use survivors::{patrol::Facts, roster::Action};

const CLINIC: u32 = 0x827e_c7f6;
const WEST: u32 = 0x837e_c7fc;
const EAST: u32 = 0x837f_07fb;

fn town() -> (VoxelWorld, Peer) {
    let mut w = VoxelWorld::new(SEED).unwrap();
    w.mode = GameMode::Survival;
    w.tick = 41;
    let peer = login(&mut w, 1);
    for home in [[-20, -10], [-20, -4], [-16, -5]] {
        assert!(!w.terrain.has_column(home));
        w.ensure_column(home).unwrap();
    }
    assert_eq!(w.frontier.roster.as_ref().unwrap().len(), 3);
    assert_eq!(w.npcs.len(), 5);
    (w, peer)
}

fn patrol(w: &VoxelWorld, id: u32) -> Facts {
    w.frontier
        .roster
        .as_ref()
        .unwrap()
        .patrol(id)
        .unwrap()
        .facts()
}

fn visitor(f: Facts) -> [f32; 3] {
    let [x, y, z] = f.end;
    [x as f32 + 0.5, y as f32, z as f32 + 0.5]
}

fn check_row(w: &VoxelWorld, rows: &PublicScene, id: u32, greeting: bool) {
    let facts = patrol(w, id);
    let row = rows.resident(id).unwrap();
    assert_eq!(row.id, facts.identity.network_id);
    assert_eq!(row.faction, facts.identity.faction as u8);
    assert_eq!(row.position, facts.position);
    assert_eq!(row.yaw, facts.yaw);
    assert_eq!(row.greeting, greeting);
}

#[test]
fn generated_factions_share_a_square_view_without_exploration_or_private_facts() {
    let (mut w, peer) = town();
    let other = login(&mut w, 2);
    // [-18,-7] sees both Z edges and the eastern road site. The
    // clinic itself sees neither road site. No terrain receipt required.
    put(&mut w, 1, [-280., 38., -104.]);
    let clinic = patrol(&w, CLINIC);
    put(&mut w, 2, visitor(clinic));
    let before = w.frontier_snapshot().unwrap();
    let tick = (w.tick, w.clock, w.survival_dirty);
    let columns = w.terrain.columns();
    let inventory = w.players[&1].character.inventory.clone();
    let first = scene(&w, 1);
    let second = scene(&w, 2);
    let keys: Vec<_> = first
        .residents()
        .iter()
        .map(|r| (r.id, r.faction))
        .collect();
    assert_eq!(
        keys,
        [
            (CLINIC, Faction::ValleyAid as u8),
            (WEST, Faction::RoadCrew as u8),
            (EAST, Faction::RoadCrew as u8),
        ]
    );
    for id in [CLINIC, WEST, EAST] {
        check_row(&w, &first, id, false);
        assert!(actors(&w, 1).iter().all(|a| a.id != id));
    }
    assert_eq!(second.residents(), &first.residents()[..1]);
    assert_eq!(w.terrain.columns(), columns);
    assert_eq!(w.frontier_snapshot().unwrap(), before);
    assert_eq!((w.tick, w.clock, w.survival_dirty), tick);
    assert_eq!(w.players[&1].character.inventory, inventory);
    assert!(w.players.values().all(|p| p.view.sent_columns.is_empty()));
    assert!(peer.is_empty() && other.is_empty());

    let owner = Character::new([1; 16], 1).unwrap();
    let roster = w.frontier.roster.as_mut().unwrap();
    let panel = roster.panel(w.clock, CLINIC, owner).unwrap();
    let claim = roster
        .prepare(w.clock, owner, panel, Action::Accept(1))
        .unwrap();
    roster.commit(w.clock, owner, claim).unwrap();
    assert_ne!(w.frontier_snapshot().unwrap(), before);
    assert_eq!(scene(&w, 1), first);
    assert_eq!(scene(&w, 2), second);
    let named = rmp_serde::to_vec_named(&first).unwrap();
    let fields: serde_json::Value = rmp_serde::from_slice(&named).unwrap();
    assert_eq!(fields[1][0].as_object().unwrap().len(), 5);
}

#[test]
fn same_tick_greeting_expires_in_sleep_and_motion_resumes_on_the_roof() {
    let (mut w, mut peer) = town();
    let f = patrol(&w, CLINIC);
    put(&mut w, 1, visitor(f));
    let greeted = tick_scene(&mut w, &mut peer);
    assert_eq!((w.tick, w.clock.elapsed_ticks()), (42, 1));
    check_row(&w, &greeted, CLINIC, true);
    let paused = patrol(&w, CLINIC);
    assert_eq!(paused.wait_ticks, f.wait_ticks);
    assert!(!w
        .frontier
        .roster
        .as_ref()
        .unwrap()
        .greeting(CLINIC, w.clock.elapsed_ticks()));

    // A viewer three columns away still receives this sleeping resident.
    let mut away = visitor(f);
    away[0] += 48.;
    put(&mut w, 1, away);
    let asleep = tick_scene(&mut w, &mut peer);
    check_row(&w, &asleep, CLINIC, false);
    assert_eq!(patrol(&w, CLINIC), paused);
    assert!(greeted.resident(CLINIC).unwrap().greeting);

    let [x, _, z] = f.start;
    let roof = terrain::standing_position(&w.terrain, x, z).unwrap();
    put(&mut w, 1, roof);
    for _ in 0..=paused.wait_ticks {
        let active = tick_scene(&mut w, &mut peer);
        check_row(&w, &active, CLINIC, false);
    }
    assert_ne!(patrol(&w, CLINIC).position, paused.position);
}

// Newly created v2 records, not a historical save file. Restore the exact
// high-half IDs before inserting the bodies into the real NPC spatial index.
fn restore_zombie(w: &mut VoxelWorld, id: u32, key: u8, feet: [f32; 3]) {
    assert_eq!(DATA_VERSION, 2);
    let n = Npc::zombie(id, [key; 16], feet);
    let data = EntityData::capture(n.uuid, &n.actor, n.body, n.attack_tick).unwrap();
    let (actor, body) = data.restore(w.tick).unwrap();
    assert_eq!(actor, n.actor);
    assert_eq!(body.position, feet);
    assert!(w.npcs.accepts(id, data.uuid));
    w.npcs.spawn((Npc {
        uuid: data.uuid,
        actor,
        body,
        attack_tick: data.attack_tick,
    },));
}

#[test]
fn restored_v2_zombies_may_share_prefixes_but_never_a_public_resident_id() {
    let (mut w, _peer) = town();
    let feet = [-280., 38., -104.];
    put(&mut w, 1, feet);
    let legacy = [CLINIC + 1, WEST + 1];
    restore_zombie(&mut w, legacy[0], 40, [-281., 38., -104.]);
    restore_zombie(&mut w, legacy[1], 41, [-282., 38., -104.]);
    let frame = actors(&w, 1);
    for id in legacy {
        assert!(frame.iter().any(|a| a.kind == 1 && a.id == id));
    }
    let rows = roundtrip(&w, 1, &frame);
    assert_eq!(rows.residents().len(), 3);
    // Deliberately bypass cross-archive validation to exercise the frame guard.
    restore_zombie(&mut w, CLINIC, 42, [-283., 38., -104.]);
    let bad = actors(&w, 1);
    assert!(bad.iter().any(|a| a.kind == 1 && a.id == CLINIC));
    assert_eq!(
        rows.validate_for(feet, &bad),
        Err(exa_protocol::frontier::Error::ResidentAsActor)
    );
    assert!(w.public_scene(1, &bad).is_err());
}
