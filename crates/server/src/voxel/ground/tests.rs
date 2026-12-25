use super::*;
use crate::voxel::{injury, mpsc, Save};
use exa_protocol::{
    frontier::ground::MAX_PAGES, GameMode, InventoryEntry, ItemInstance, PlayerInput,
    ServerMessage, Snapshot3d, AIR, CROWBAR, STONE,
};

mod actions;
mod baseline;

const FEET: [f32; 3] = [30.5, 7., 31.5];
struct Peer {
    id: u32,
    rx: mpsc::Receiver<ServerMessage>,
    previous: Option<GroundState>,
    rows: Vec<GroundItem3d>,
}

fn world(count: usize) -> VoxelWorld {
    let mut w = VoxelWorld::fixture(12345);
    w.npcs.clear();
    w.tick = 41;
    let mut row = w.ground.items_for_test_mut().pop().unwrap();
    row.position = [38.5, 7., 31.5];
    // IDs deliberately differ from indices and run in reverse order.
    for i in (1..=count).rev() {
        row.id = i as u32;
        w.ground.items_for_test_mut().push(row.clone());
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
    Peer {
        id,
        rx,
        previous: None,
        rows: Vec::new(),
    }
}

fn login(w: &mut VoxelWorld, id: u32, profile: u8) -> Peer {
    let (tx, rx) = mpsc::channel(4);
    w.register_profile(id, [profile; 16], format!("Ground{profile}"), tx)
        .unwrap();
    Peer {
        id,
        rx,
        previous: None,
        rows: Vec::new(),
    }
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

fn receive(w: &VoxelWorld, peer: &mut Peer) -> Snapshot3d {
    let expected = GroundState {
        player_id: peer.id,
        tick: w.tick,
        total: w.ground.items_for_test().len(),
    };
    let mut staged = Vec::new();
    let mut result = None;
    while let Ok(msg) = peer.rx.try_recv() {
        match msg {
            ServerMessage::GroundPage(page) => {
                assert!(result.is_none());
                page.validate_for(expected, staged.len(), w.registry)
                    .unwrap();
                staged.extend(page.into_rows());
            }
            ServerMessage::World3d(frame) => assert!(result.replace(frame).is_none()),
            _ => {}
        }
    }
    let frame = result.expect("one v37 world");
    assert_eq!(frame.frontier.tick, w.tick);
    frame
        .frontier
        .validate_for(w.mode, peer.id, &frame.snapshot, w.registry)
        .unwrap();
    let pages = (!staged.is_empty()).then_some(expected);
    let next = frame
        .ground
        .validate_for(
            peer.id,
            w.tick,
            &frame.snapshot.items,
            pages,
            peer.previous,
            w.registry,
        )
        .unwrap();
    assert_eq!(next, expected);
    assert_eq!(w.players[&peer.id].view.ground_state, Some(next));
    match frame.ground {
        GroundUpdate::Inline => peer.rows.clone_from(&frame.snapshot.items),
        GroundUpdate::Paged { .. } => peer.rows = staged,
        GroundUpdate::Delta { removed, .. } => {
            assert_eq!(removed, w.ground.removed());
            for id in removed {
                let index = peer.rows.iter().position(|row| row.id == id).unwrap();
                peer.rows.remove(index);
            }
        }
    }
    assert_eq!(peer.rows, w.ground.items_for_test().clone());
    peer.previous = Some(next);
    frame.snapshot
}

fn first(w: &VoxelWorld, id: u32) -> GroundFrame {
    let frame = w.ground_frame(id, None).unwrap();
    assert_eq!(
        frame.next,
        GroundState {
            player_id: id,
            tick: w.tick,
            total: w.ground.items_for_test().len(),
        }
    );
    if w.ground.items_for_test().len() <= INLINE_LIMIT {
        assert_eq!(frame.update, GroundUpdate::Inline);
        assert!(frame.pages.is_empty());
        assert_eq!(frame.inline, w.ground.items_for_test().clone());
    } else {
        assert_eq!(
            frame.update,
            GroundUpdate::Paged {
                total: w.ground.items_for_test().len()
            }
        );
        assert!(frame.inline.is_empty());
        let mut offset = 0;
        for page in &frame.pages {
            page.validate_for(frame.next, offset, w.registry).unwrap();
            let end = (offset + PAGE_SIZE).min(w.ground.items_for_test().len());
            assert_eq!(page.rows(), &w.ground.items_for_test().clone()[offset..end]);
            offset = end;
        }
        assert_eq!(offset, w.ground.items_for_test().clone().len());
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
    assert_eq!(frame.next.total, w.ground.items_for_test().clone().len());
    frame.next
}
