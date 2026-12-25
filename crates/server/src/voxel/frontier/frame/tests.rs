//! Check the actual v37 envelope and independent repeat projections.
use crate::voxel::*;
use exa_protocol::frontier::{
    frame::FrontierSnapshot,
    private::{PrivateSnapshot, Selection},
};

mod community;
mod rejection;
mod vehicles;

const SEED: u64 = 12345;
type Peer = mpsc::Receiver<ServerMessage>;

fn login(w: &mut VoxelWorld, id: u32) -> Peer {
    // As in scene tests, leave too little room for new terrain streaming.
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

fn receive(rx: &mut Peer) -> Snapshot3d {
    envelope(rx).snapshot
}

fn envelope(rx: &mut Peer) -> exa_protocol::frontier::world::WorldFrame {
    let mut received = None;
    while let Ok(message) = rx.try_recv() {
        if let ServerMessage::World3d(world_frame) = &message {
            let bytes = rmp_serde::to_vec(&message).unwrap();
            assert!(bytes.len() <= exa_codec::frame::MAX_BODY);
            let ServerMessage::World3d(decoded) = rmp_serde::from_slice(&bytes).unwrap() else {
                panic!("expected v37 envelope")
            };
            assert_eq!(&decoded, world_frame);
            assert!(received.replace(*decoded).is_none(), "multiple World3d");
        }
    }
    received.expect("missing World3d")
}

fn step(w: &mut VoxelWorld, peers: &mut [Peer; 2]) -> [Snapshot3d; 2] {
    let next = w.tick + 1;
    w.tick();
    assert_eq!(w.tick, next);
    let [a, b] = peers;
    [(1, a), (2, b)].map(|(id, peer)| {
        let frame = envelope(peer);
        assert_eq!(
            frame.frontier,
            w.frontier_frame(id, &frame.snapshot).unwrap()
        );
        frame.snapshot
    })
}

fn roundtrip(w: &mut VoxelWorld, id: u32, snapshot: &Snapshot3d) -> FrontierSnapshot {
    let frame = w.frontier_frame(id, snapshot).unwrap();
    assert_eq!((frame.tick, frame.clock), (w.tick, w.clock));
    let bytes = rmp_serde::to_vec(&(snapshot, &frame)).unwrap();
    let (original, decoded): (Snapshot3d, FrontierSnapshot) =
        rmp_serde::from_slice(&bytes).unwrap();
    assert_eq!(&original, snapshot);
    assert_eq!(decoded, frame);
    decoded
        .validate_for(w.mode, id, &original, w.registry)
        .unwrap();
    decoded
}

fn public(frame: &FrontierSnapshot) -> Vec<u8> {
    rmp_serde::to_vec(&(frame.tick, frame.clock, &frame.scene, &frame.notices)).unwrap()
}

fn private(frame: &FrontierSnapshot) -> &PrivateSnapshot {
    frame.private.as_deref().expect("living recipient")
}

fn observer(frame: &FrontierSnapshot) {
    let view = private(frame);
    assert_eq!(view.player_id, 2);
    assert_eq!((view.scores.valley_aid, view.scores.road_crew), (0, 0));
    assert_eq!(view.tracking.total, 0);
    assert!(view.tracking.rows.is_empty());
    assert!(view.selection.is_none() && view.receipt.is_none() && view.vehicle_result.is_none());
}

// All these pairs have the same public visibility. Read both orders under
// the same borrow, including when a panel is first materialized this tick.
fn compare(
    w: &mut VoxelWorld,
    [a, b]: &[Snapshot3d; 2],
    observer_first: bool,
) -> [FrontierSnapshot; 2] {
    let before = (w.tick, w.clock, w.survival_dirty);
    let bags = [1, 2].map(|id| w.players[&id].character.inventory.clone());
    let (first, second) = if observer_first {
        let second = roundtrip(w, 2, b);
        (roundtrip(w, 1, a), second)
    } else {
        (roundtrip(w, 1, a), roundtrip(w, 2, b))
    };
    assert_eq!(public(&first), public(&second));
    assert!(first.validate_for(w.mode, 2, b, w.registry).is_err());
    assert!(second.validate_for(w.mode, 1, a, w.registry).is_err());
    let settled = w.frontier_snapshot().unwrap();
    if observer_first {
        assert_eq!(roundtrip(w, 1, a), first);
        assert_eq!(roundtrip(w, 2, b), second);
    } else {
        assert_eq!(roundtrip(w, 2, b), second);
        assert_eq!(roundtrip(w, 1, a), first);
    }
    assert_eq!(w.frontier_snapshot().unwrap(), settled);
    assert_eq!((w.tick, w.clock, w.survival_dirty), before);
    assert_eq!(
        [1, 2].map(|id| w.players[&id].character.inventory.clone()),
        bags
    );
    [first, second]
}
