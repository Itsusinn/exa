use crate::voxel::{
    survivors::{
        patrol::{Facts, LOCAL_LIMIT},
        roster::{External, ResidentRecord, Roster, Snapshot},
        Identity,
    },
    *,
};
use exa_model::{
    community::{Faction, Stock},
    relief::Relief,
};
use exa_simulation::targeting::resident::Sight;

mod obstacles;
mod town;

const SEED: u64 = 12345;
const START: [f32; 3] = [-17.5, 15., -8.5];
const NEAR: [f32; 3] = [-15., 15., -8.5];
const FAR: [f32; 3] = [16., 15., -8.5];

type Peer = mpsc::Receiver<ServerMessage>;

fn login(w: &mut VoxelWorld, id: u32) -> Peer {
    // Drain every frame, but don't let exploration via streaming change the fixture.
    let (tx, rx) = mpsc::channel(4);
    w.register_profile(id, [id as u8; 16], format!("Walker{id}"), tx)
        .unwrap();
    rx
}

fn put(w: &mut VoxelWorld, id: u32, position: [f32; 3]) {
    w.players.get_mut(&id).unwrap().character.body = Body {
        position,
        grounded: true,
        ..Default::default()
    };
}

fn step(w: &mut VoxelWorld, peers: &mut [Peer]) {
    let before = w.tick;
    w.tick();
    assert_eq!(w.tick, before + 1);
    for peer in peers {
        let mut frames = 0;
        while let Ok(msg) = peer.try_recv() {
            frames += usize::from(matches!(msg, ServerMessage::World3d(_)));
        }
        assert_eq!(frames, 1);
    }
}

fn roster(w: &VoxelWorld) -> &Roster {
    w.frontier.roster.as_ref().unwrap()
}

fn facts(w: &VoxelWorld, id: u32) -> Facts {
    roster(w).patrol(id).unwrap().facts()
}

fn greeting(w: &VoxelWorld, id: u32) -> bool {
    roster(w).greeting(id, w.tick)
}

fn record(faction: Faction, position: [f32; 3]) -> ResidentRecord {
    let start = position.map(|v| v.floor() as i32);
    let mut end = start;
    end[2] += 1;
    let ledger = Relief::new(Stock::new(faction), 0).unwrap().fields();
    ResidentRecord {
        patrol: Facts {
            identity: Identity::for_home(SEED, column_at(position), faction).unwrap(),
            start,
            end,
            position,
            yaw: 0.,
            outbound: true,
            wait_ticks: 0,
        },
        faction_id: faction as u8,
        revision: 1,
        created_at: 0,
        tick: 0,
        serial: 1,
        stock: ledger.stock.fields(),
        phase: ledger.phase,
    }
}

// Controlled, valid patrol checkpoints for seams and reservations which cannot
// be arranged at will in the real town. No runtime occupancy is mocked.
fn flat(residents: Vec<ResidentRecord>) -> VoxelWorld {
    let mut map = Grid::unknown();
    for x in (-48..48).step_by(16) {
        for z in [-16, 0] {
            for y in (0..WORLD_HEIGHT).step_by(16) {
                assert!(map.apply_chunk([x, y, z], &[AIR; 4096]));
            }
            for i in x..x + 16 {
                for k in z..z + 16 {
                    map.set([i, 14, k], PLANK);
                }
            }
        }
    }
    let mut w = VoxelWorld::with_map(SEED, map).unwrap();
    w.spawn_sites = vec![FAR, [19., 15., -8.5]];
    w.mode = GameMode::Survival;
    w.npcs.clear();
    w.ground.items_for_test_mut().clear();
    w.frontier.roster = Some(
        Roster::restore(
            SEED,
            w.clock,
            &w.survival.lives,
            &Snapshot {
                seed: SEED,
                as_of: 0,
                residents,
                scores: vec![],
            },
            &w.terrain,
            External {
                other_entities: 0,
                taken: &|_, _| false,
                occupied: &|_| false,
            },
        )
        .unwrap(),
    );
    w
}

fn room() -> (VoxelWorld, u32, [Peer; 1]) {
    let r = record(Faction::ValleyAid, START);
    let mut w = flat(vec![r]);
    let peer = login(&mut w, 1);
    (w, r.patrol.identity.network_id, [peer])
}

#[test]
fn foot_radius_union_pause_and_one_step_on_wake() {
    let (mut w, id, [one]) = room();
    let mut peers = [one, login(&mut w, 2)];
    let initial = facts(&w, id);
    // 32 horizontal metres plus a real height difference is outside.
    w.terrain.set([14, 15, -9], STONE);
    put(&mut w, 1, [14.5, 16., -8.5]);
    step(&mut w, &mut peers);
    assert_eq!(facts(&w, id), initial);
    w.terrain.set([14, 15, -9], AIR);
    put(&mut w, 1, [14.5, 15., -8.5]);
    step(&mut w, &mut peers);
    let first = facts(&w, id);
    assert!((distance(first.position, START) - 0.04).abs() < 0.004);
    for (player, x) in [(1, -11.), (2, -24.)] {
        put(&mut w, player, [x, 15., -8.5]);
    }
    assert_eq!(w.active_residents(), [id]);
    step(&mut w, &mut peers);
    let second = facts(&w, id);
    assert!((distance(first.position, second.position) - 0.04).abs() < 0.004);
    put(&mut w, 1, FAR);
    put(&mut w, 2, [19., 15., -8.5]);
    for _ in 0..90 {
        step(&mut w, &mut peers);
        assert_eq!(facts(&w, id), second);
    }
    put(&mut w, 1, [-11., 15., -8.5]);
    step(&mut w, &mut peers);
    let awake = facts(&w, id);
    assert!((distance(awake.position, second.position) - 0.04).abs() < 0.004);
    println!(
        "at_32m={:?} two_observers={:?} asleep_ticks=90 wake={:?} tick={}",
        first.position, second.position, awake.position, w.tick
    );
    for player in [1, 2] {
        w.unregister_player(player);
    }
    let paused = (w.tick, w.clock, w.frontier_snapshot().unwrap());
    w.tick();
    assert_eq!((w.tick, w.clock, w.frontier_snapshot().unwrap()), paused);
}

#[test]
fn tie_across_negative_seam_does_not_authorize_or_latch() {
    let (mut w, id, [one]) = room();
    let mut peers = [one, login(&mut w, 2)];
    put(&mut w, 2, [-20., 15., -8.5]);
    put(&mut w, 1, NEAR);
    step(&mut w, &mut peers);
    assert!(greeting(&w, id));
    assert!(!roster(&w).greeting(id, w.tick + 1));
    let f = facts(&w, id);
    assert_eq!(f.position, START);
    assert_eq!(f.yaw, std::f32::consts::FRAC_PI_2);
    let data = w.resident_local(id).unwrap();
    let local = data.local(&w.terrain);
    assert_eq!(local.players.len(), 2);
    let patrol = roster(&w).patrol(id).unwrap();
    let sight = Sight::new(
        local.grid,
        f.position,
        local.players,
        local.others,
        local.vehicles,
    )
    .unwrap();
    for (viewer, yaw) in [(1, -f.yaw), (2, f.yaw)] {
        assert!(patrol.can_interact(viewer, f.identity, &local));
        assert!(sight.target_distance(viewer, yaw, 0.).is_some());
        assert!(sight.target_distance(viewer, -yaw, 0.).is_none());
    }
    put(&mut w, 1, FAR);
    put(&mut w, 2, [19., 15., -8.5]);
    step(&mut w, &mut peers);
    assert_eq!(facts(&w, id), f);
    assert!(!greeting(&w, id));
}

#[test]
fn invalid_generation_and_closed_peer_stay_solid_until_removed_but_cannot_greet() {
    let (mut w, id, mut peer) = room();
    put(&mut w, 1, NEAR);
    step(&mut w, &mut peer);
    assert!(greeting(&w, id));
    w.players.get_mut(&1).unwrap().character.life.generation += 1;
    let data = w.resident_local(id).unwrap();
    let local = data.local(&w.terrain);
    assert!(local.players.is_empty());
    assert_eq!(local.others, &[w.players[&1].character.body.position]);
    w.players.get_mut(&1).unwrap().character.life.generation -= 1;
    drop(peer);
    let before = facts(&w, id);
    let data = w.resident_local(id).unwrap();
    assert_eq!(data.local(&w.terrain).others.len(), 1);
    w.tick();
    assert_eq!(w.player_count(), 0);
    assert_eq!(facts(&w, id), before);
    assert!(!greeting(&w, id));
    let mut peer = [login(&mut w, 1)];
    put(&mut w, 1, NEAR);
    step(&mut w, &mut peer);
    assert!(greeting(&w, id));
    w.players
        .get_mut(&1)
        .unwrap()
        .hurt(injury::Damage::OutOfWorld);
    for _ in 0..2 {
        step(&mut w, &mut peer);
        assert_eq!(w.players[&1].life_phase(), LifePhase::AwaitingSuccessor);
        assert!(!greeting(&w, id));
        assert_eq!(facts(&w, id).position, START);
        let data = w.resident_local(id).unwrap();
        let local = data.local(&w.terrain);
        assert!(local.players.is_empty() && local.others.is_empty());
    }
}
