use super::*;
use crate::voxel::{injury, mpsc, Save};
use exa_protocol::{
    frontier::ground::MAX_PAGES, GameMode, InventoryEntry, ItemInstance, PlayerInput,
    ServerMessage, Snapshot3d, AIR, CROWBAR, STONE,
};

mod actions;
mod baseline;

const FEET: [f32; 3] = [30.5, 7., 31.5];
type Peer = mpsc::Receiver<ServerMessage>;

fn world(count: usize) -> VoxelWorld {
    let mut w = VoxelWorld::fixture(12345);
    w.npcs.clear();
    w.tick = 41;
    let mut row = w.items.pop().unwrap();
    row.position = [38.5, 7., 31.5];
    // IDs deliberately differ from indices and run in reverse order.
    for i in (1..=count).rev() {
        row.id = i as u32;
        w.items.push(row.clone());
    }
    w
}

fn tool(row: &mut GroundItem3d, byte: u8) {
    row.item_id = CROWBAR.into();
    row.instance = Some(ItemInstance {
        uuid: [byte; 16],
        durability: 17,
    });
}

fn join(w: &mut VoxelWorld, id: u32, pos: [f32; 3]) -> Peer {
    // Leave too little space for new terrain streaming.
    let (tx, rx) = mpsc::channel(4);
    w.register_at(id, tx, pos).unwrap();
    rx
}

fn login(w: &mut VoxelWorld, id: u32, profile: u8) -> Peer {
    let (tx, rx) = mpsc::channel(4);
    w.register_profile(id, [profile; 16], format!("Ground{profile}"), tx)
        .unwrap();
    rx
}

fn pick() -> PlayerInput {
    PlayerInput {
        pickup: true,
        ..Default::default()
    }
}

fn step(w: &mut VoxelWorld) {
    let next = w.tick + 1;
    w.tick();
    assert_eq!(w.tick, next);
}

fn receive(w: &VoxelWorld, rx: &mut Peer) -> Snapshot3d {
    let mut result = None;
    while let Ok(msg) = rx.try_recv() {
        if let ServerMessage::World3d(snapshot) = msg {
            assert!(result.replace(snapshot).is_none());
        }
    }
    let snapshot = result.expect("one protocol-36 snapshot");
    assert_eq!(snapshot.items, w.items);
    snapshot
}

fn first(w: &VoxelWorld, id: u32) -> GroundFrame {
    let frame = w.ground_frame(id, None).unwrap();
    assert_eq!(
        frame.next,
        GroundState {
            player_id: id,
            tick: w.tick,
            total: w.items.len(),
        }
    );
    if w.items.len() <= INLINE_LIMIT {
        assert_eq!(frame.update, GroundUpdate::Inline);
        assert!(frame.pages.is_empty());
        assert_eq!(frame.inline, w.items);
    } else {
        assert_eq!(
            frame.update,
            GroundUpdate::Paged {
                total: w.items.len()
            }
        );
        assert!(frame.inline.is_empty());
        let mut offset = 0;
        for page in &frame.pages {
            page.validate_for(frame.next, offset, w.registry).unwrap();
            let end = (offset + PAGE_SIZE).min(w.items.len());
            assert_eq!(page.rows(), &w.items[offset..end]);
            offset = end;
        }
        assert_eq!(offset, w.items.len());
    }
    frame
}

fn delta(w: &VoxelWorld, prev: GroundState, removed: &[u32]) -> GroundState {
    let frame = w.ground_frame(prev.player_id, Some(prev)).unwrap();
    assert!(frame.pages.is_empty() && frame.inline.is_empty());
    assert_eq!(
        frame.update,
        GroundUpdate::Delta {
            base_tick: prev.tick,
            before: prev.total,
            removed: removed.to_vec(),
        }
    );
    assert_eq!(frame.next.tick, prev.tick + 1);
    assert_eq!(frame.next.player_id, prev.player_id);
    assert_eq!(frame.next.total, w.items.len());
    frame.next
}
