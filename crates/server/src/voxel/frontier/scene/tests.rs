use crate::voxel::*;
use exa_protocol::frontier::PublicScene;

mod residents;
mod vehicles;

const SEED: u64 = 12345;
type Peer = mpsc::Receiver<ServerMessage>;

fn login(w: &mut VoxelWorld, id: u32) -> Peer {
    // Leave too little room for terrain streaming during a test tick.
    let (tx, rx) = mpsc::channel(4);
    w.register_profile(id, [id as u8; 16], format!("Viewer{id}"), tx)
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

// For staged bindings a tick would move the pedestrian body. Reproduce the
// tick's player prefix, then use the real spatial query and actor ordering.
fn actors(w: &VoxelWorld, viewer: u32) -> Vec<Actor3d> {
    let mut players: Vec<_> = w
        .players
        .iter()
        .filter(|(_, p)| p.life_phase() != LifePhase::AwaitingSuccessor)
        .map(|(&id, p)| Actor3d {
            id,
            kind: 0,
            position: p.character.body.position,
            yaw: p.character.yaw,
            hp: p.character.hp,
            max_hp: 100,
        })
        .collect();
    players.sort_by_key(|a| a.id);
    w.npcs
        .actors(w.players[&viewer].character.body.position, &players)
}

fn roundtrip(w: &VoxelWorld, viewer: u32, frame: &[Actor3d]) -> PublicScene {
    let scene = w.public_scene(viewer, frame).unwrap();
    let bytes = rmp_serde::to_vec(&scene).unwrap();
    let decoded: PublicScene = rmp_serde::from_slice(&bytes).unwrap();
    decoded
        .validate_for(w.players[&viewer].character.body.position, frame)
        .unwrap();
    assert_eq!(decoded, scene);
    decoded
}

fn scene(w: &VoxelWorld, viewer: u32) -> PublicScene {
    roundtrip(w, viewer, &actors(w, viewer))
}

// Inspect the actual actor slice sent in World3d.snapshot.
fn tick_scene(w: &mut VoxelWorld, rx: &mut Peer) -> PublicScene {
    w.tick();
    let mut snapshot = None;
    while let Ok(message) = rx.try_recv() {
        if let ServerMessage::World3d(world_frame) = message {
            assert_eq!(
                world_frame.frontier.scene,
                w.public_scene(1, &world_frame.snapshot.actors).unwrap()
            );
            let frame = world_frame.snapshot;
            assert!(snapshot.replace(frame).is_none());
        }
    }
    let frame = snapshot.unwrap();
    assert_eq!(frame.body.position, w.players[&1].character.body.position);
    assert_eq!(frame.actors, actors(w, 1));
    roundtrip(w, 1, &frame.actors)
}

#[test]
fn survival_requires_the_current_profile_and_roster_even_without_cars() {
    let mut w = VoxelWorld::fixture(SEED);
    w.mode = GameMode::Survival;
    let _peer = login(&mut w, 1);
    let frame = actors(&w, 1);
    assert!(w.public_scene(2, &frame).is_err());
    assert!(w.public_scene(1, &[]).is_err());
    let roster = w.frontier.roster.take();
    assert!(w.public_scene(1, &frame).is_err());
    assert!(w.frontier.roster.is_none());
    w.frontier.roster = roster;
    let p = w.players.get_mut(&1).unwrap();
    let uuid = p.profile.uuid.take();
    assert!(w.public_scene(1, &frame).is_err());
    let p = w.players.get_mut(&1).unwrap();
    p.profile.uuid = uuid;
    p.character.life.generation += 1;
    assert!(w.public_scene(1, &frame).is_err());
    w.players.get_mut(&1).unwrap().character.life.generation -= 1;
    assert_eq!(scene(&w, 1), PublicScene::default());
}

#[test]
fn dead_viewer_can_receive_a_scene_without_an_actor() {
    let mut w = VoxelWorld::fixture(SEED);
    w.mode = GameMode::Survival;
    w.npcs.clear();
    let mut peer = login(&mut w, 1);
    let live = actors(&w, 1);
    w.players
        .get_mut(&1)
        .unwrap()
        .hurt(injury::Damage::OutOfWorld);
    w.end_life(1);
    assert!(w.awaiting_successor(1));
    assert!(actors(&w, 1).is_empty());
    assert!(w.public_scene(1, &live).is_err());
    assert_eq!(tick_scene(&mut w, &mut peer), PublicScene::default());
    assert!(w.awaiting_successor(1));
}
