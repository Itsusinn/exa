use crate::voxel::*;
use exa_protocol::frontier::{
    ground::{GroundState, GroundUpdate, INLINE_LIMIT, MAX_ITEMS, MAX_PAGES, PAGE_SIZE},
    world::WorldFrame,
};

mod continuous;
mod horizon;

type Peer = mpsc::Receiver<ServerMessage>;

impl VoxelWorld {
    pub(crate) fn paged_login_fixture() -> Self {
        let mut w = world(MAX_ITEMS);
        w.mode = GameMode::Survival;
        w
    }

    pub(crate) fn retire_command_viewer(&mut self) {
        self.players
            .get_mut(&1)
            .unwrap()
            .hurt(injury::Damage::OutOfWorld);
        self.end_life(1);
        assert!(self.awaiting_successor(1));
    }

    pub(crate) fn remove_command_roster(&mut self) {
        assert!(self.frontier.roster.take().is_some());
    }

    // Some simulation fixtures skip hundreds of ticks without any network
    // traffic. Their next inline snapshot starts a new observation window.
    pub(in crate::voxel) fn restart_inline_after_skip(&mut self) {
        assert!(self.ground.items_for_test().len() <= INLINE_LIMIT);
        for p in self.players.values_mut() {
            let prev = p.view.ground_state.take().unwrap();
            assert!(prev.tick < self.tick);
            assert_eq!(prev.total, self.ground.items_for_test().clone().len());
        }
    }

    // Synthetic states (e.g. a seat without a driver profile) can exercise
    // simulation, but must not be transmitted. Inspect the actual projection
    // immediately before the failing check, without unregistering the fixture.
    pub(in crate::voxel) fn rejected_step(&mut self, id: u32) -> Snapshot3d {
        let ids = self.settle_tick().unwrap();
        assert!(ids.contains(&id));
        let actors = self.player_actors();
        let ground = self.ground_frame(id, None).unwrap();
        assert_eq!(ground.update, GroundUpdate::Inline);
        let snapshot = self.live_snapshot(id, &actors, ground.inline);
        assert!(self.frontier_frame(id, &snapshot).is_err());
        snapshot
    }
}

fn world(total: usize) -> VoxelWorld {
    let mut w = VoxelWorld::fixture(12345);
    w.npcs.clear();
    let row = w.ground.items_for_test_mut().pop().unwrap();
    w.ground.replace_items(
        (1..=total)
            .rev()
            .map(|id| GroundItem3d {
                id: id as u32,
                position: [38.5, 7., 31.5],
                ..row.clone()
            })
            .collect(),
    );
    w
}

fn join(w: &mut VoxelWorld, id: u32, capacity: usize) -> Peer {
    let (tx, rx) = mpsc::channel(capacity);
    w.register_at(id, tx, [28.5 + id as f32, 7., 31.5]).unwrap();
    assert!(w.players[&id].view.ground_state.is_none());
    rx
}

fn wire(message: ServerMessage) -> ServerMessage {
    let bytes = rmp_serde::to_vec(&message).unwrap();
    assert!(bytes.len() <= exa_codec::frame::MAX_BODY);
    let decoded: ServerMessage = rmp_serde::from_slice(&bytes).unwrap();
    assert_eq!(message, decoded);
    decoded
}

fn received(peer: &mut Peer) -> WorldFrame {
    let ServerMessage::World3d(frame) = wire(peer.try_recv().unwrap()) else {
        panic!("expected world after all pages")
    };
    assert!(peer.is_empty());
    *frame
}

#[test]
fn first_tick_preserves_inline_threshold_and_all_twenty_five_ordered_pages() {
    for total in [0, 1, INLINE_LIMIT, INLINE_LIMIT + 1, MAX_ITEMS] {
        let mut w = world(total);
        let mut peer = join(&mut w, 1, 64);
        for _ in 1..TICKS_PER_SECOND {
            w.advance_calendar().unwrap();
        }
        w.tick();
        // Ignore terrain/industry traffic only before the clock. No other
        // message is allowed between that clock, the pages and the world.
        loop {
            match peer.try_recv().unwrap() {
                ServerMessage::Chunk3d { .. } | ServerMessage::EquipmentState { .. } => {}
                msg => {
                    assert_eq!(msg, w.clock_sync());
                    break;
                }
            }
        }
        let state = GroundState {
            player_id: 1,
            tick: w.tick,
            total,
        };
        assert_eq!(w.players[&1].view.ground_state, Some(state));
        let paged = total > INLINE_LIMIT;
        if paged {
            let mut offset = 0;
            for rows in w.ground.items_for_test().chunks(PAGE_SIZE) {
                let ServerMessage::GroundPage(page) = wire(peer.try_recv().unwrap()) else {
                    panic!("missing page at {offset}")
                };
                page.validate_for(state, offset, w.registry).unwrap();
                assert_eq!(page.rows(), rows);
                offset += rows.len();
            }
            assert_eq!(offset, total);
            if total == MAX_ITEMS {
                assert_eq!(total.div_ceil(PAGE_SIZE), MAX_PAGES);
                assert_eq!(MAX_PAGES, 25);
            }
        }
        let frame = received(&mut peer);
        assert_eq!(
            (frame.frontier.tick, frame.frontier.clock),
            (w.tick, w.clock)
        );
        assert!(frame.frontier.private.is_none());
        if paged {
            assert!(frame.snapshot.items.is_empty());
            assert_eq!(frame.ground, GroundUpdate::Paged { total });
        } else {
            assert_eq!(frame.snapshot.items, w.ground.items_for_test().clone());
            assert_eq!(frame.ground, GroundUpdate::Inline);
        }
    }
}

#[test]
fn sync_batch_one_slot_short_and_closed_peer_do_not_affect_the_other_viewer() {
    let mut w = world(PAGE_SIZE + 1);
    let mut short = join(&mut w, 1, 4);
    w.players[&1]
        .connection
        .tx
        .try_send(ServerMessage::Pong { seq: 9 })
        .unwrap();
    let mut closed = join(&mut w, 2, 4);
    closed.close();
    let mut open = join(&mut w, 3, 4);
    for _ in 1..TICKS_PER_SECOND {
        w.advance_calendar().unwrap();
    }
    w.tick();
    assert_eq!(short.try_recv().unwrap(), ServerMessage::Pong { seq: 9 });
    assert!(short.is_empty() && short.is_closed() && closed.is_empty());
    assert_eq!(w.player_count(), 1);
    assert_eq!(open.try_recv().unwrap(), w.clock_sync());
    for rows in w.ground.items_for_test().chunks(PAGE_SIZE) {
        let ServerMessage::GroundPage(page) = open.try_recv().unwrap() else {
            panic!("missing page")
        };
        assert_eq!(page.rows(), rows);
    }
    let frame = received(&mut open);
    assert_eq!(
        frame
            .snapshot
            .actors
            .iter()
            .map(|a| a.id)
            .collect::<Vec<_>>(),
        [1, 2, 3]
    );
    w.tick();
    let next = received(&mut open);
    assert_eq!(next.snapshot.actors.len(), 1);
    assert_eq!(
        next.ground,
        GroundUpdate::Delta {
            base_tick: frame.frontier.tick,
            before: PAGE_SIZE + 1,
            removed: vec![]
        }
    );
}

#[test]
fn no_prefix_or_cache_advance_on_full_queue_bad_ground_or_invalid_scene() {
    let mut w = world(1);
    let mut rx = join(&mut w, 1, 1);
    w.tick();
    let previous = w.players[&1].view.ground_state.unwrap();
    assert_eq!(w.settle_tick().unwrap(), [1]);
    let actors = w.player_actors();
    assert!(w.queue_frame(1, &actors, false).is_err());
    assert_eq!(w.players[&1].view.ground_state, Some(previous));
    assert_eq!(received(&mut rx).frontier.tick, previous.tick);
    assert!(w.queue_frame(1, &[], false).is_err());
    assert!(rx.is_empty());
    assert_eq!(w.players[&1].view.ground_state, Some(previous));
    rx.close();
    assert!(w.queue_frame(1, &actors, false).is_err());
    assert!(rx.is_empty());
    assert_eq!(w.players[&1].view.ground_state, Some(previous));
    let mut w = world(PAGE_SIZE + 1);
    let mut rx = join(&mut w, 1, 4);
    w.ground.items_for_test_mut()[PAGE_SIZE].id = w.ground.items_for_test_mut()[0].id;
    for _ in 1..TICKS_PER_SECOND {
        w.advance_calendar().unwrap();
    }
    w.tick();
    assert!(rx.is_closed() && rx.try_recv().is_err());
    assert_eq!(w.player_count(), 0);
}

#[test]
fn same_tick_pickup_delta_and_new_baseline_keep_tracking_and_inventory_private() {
    use exa_protocol::frontier::private::PageRequest;
    let total = INLINE_LIMIT + 2;
    let mut w = world(total);
    w.mode = GameMode::Survival;
    w.spawn_sites = vec![[28.5, 7., 32.5], [32.5, 7., 32.5]];
    let login = |w: &mut VoxelWorld, id, uuid| {
        let (tx, rx) = mpsc::channel(4);
        w.register_profile(id, [uuid; 16], format!("Ground{id}"), tx)
            .unwrap();
        assert!(w.players[&id].view.ground_state.is_none());
        rx
    };
    let mut a = login(&mut w, 1, 11);
    w.ground.items_for_test_mut()[0].position = w.players[&1].character.body.position;
    let pickup = w.ground.items_for_test_mut()[0].id;
    w.tick();
    assert!(matches!(
        a.try_recv().unwrap(),
        ServerMessage::GroundPage(_)
    ));
    let first = received(&mut a);
    assert_eq!(first.ground, GroundUpdate::Paged { total });
    let mut b = login(&mut w, 2, 22);
    let bag = w.players[&2].character.inventory.clone();
    w.tracking_request(
        1,
        PageRequest {
            player_id: 1,
            generation: 1,
            request_id: 42,
            after: None,
        },
    )
    .unwrap();
    w.input_for_life(
        1,
        1,
        1,
        PlayerInput {
            pickup: true,
            ..Default::default()
        },
    )
    .unwrap();
    w.tick();
    let owner = received(&mut a);
    let ServerMessage::GroundPage(page) = wire(b.try_recv().unwrap()) else {
        panic!("missing late baseline")
    };
    page.validate_for(w.players[&2].view.ground_state.unwrap(), 0, w.registry)
        .unwrap();
    assert_eq!(page.rows(), w.ground.items_for_test().clone());
    let other = received(&mut b);
    assert_eq!(owner.frontier.tick, other.frontier.tick);
    assert_eq!(owner.snapshot.actors, other.snapshot.actors);
    assert_eq!(owner.frontier.scene, other.frontier.scene);
    assert_eq!(owner.frontier.notices, other.frontier.notices);
    assert!(owner.snapshot.items.is_empty() && other.snapshot.items.is_empty());
    assert_eq!(
        owner.ground,
        GroundUpdate::Delta {
            base_tick: first.frontier.tick,
            before: total,
            removed: vec![pickup]
        }
    );
    assert_eq!(other.ground, GroundUpdate::Paged { total: total - 1 });
    assert_eq!((owner.snapshot.seq, other.snapshot.seq), (1, 0));
    assert_ne!(owner.snapshot.inventory, first.snapshot.inventory);
    assert_eq!(other.snapshot.inventory, bag);
    assert_eq!(owner.frontier.private.unwrap().tracking.request_id, 42);
    assert_eq!(other.frontier.private.unwrap().tracking.request_id, 0);
    w.unregister_player(1);
    assert!(a.is_closed());
    let mut again = login(&mut w, 3, 11);
    w.tick();
    let ServerMessage::GroundPage(page) = again.try_recv().unwrap() else {
        panic!("relogin needs baseline")
    };
    page.validate_for(w.players[&3].view.ground_state.unwrap(), 0, w.registry)
        .unwrap();
    let fresh = received(&mut again);
    let tracking = fresh.frontier.private.unwrap();
    assert_eq!((tracking.player_id, tracking.tracking.request_id), (3, 0));
    assert_eq!(fresh.ground, GroundUpdate::Paged { total: total - 1 });
    assert_eq!(
        received(&mut b).ground,
        GroundUpdate::Delta {
            base_tick: other.frontier.tick,
            before: total - 1,
            removed: vec![]
        }
    );
}

#[test]
fn max_sync_batch_reserves_exactly_twenty_seven_live_slots() {
    let mut w = world(MAX_ITEMS);
    // Optional input for the separate exa-client Session/QUIC integration run.
    // Use a fresh directory even when the environment variable is inherited.
    if std::env::var_os("EXA_EXPORT_GROUND_FIXTURE").is_some() {
        let dir = tempfile::tempdir().unwrap();
        w.save(&dir.path().join("world.bin")).unwrap();
        println!("ground_fixture={}", dir.keep().join("world.bin").display());
    }
    let mut peer = join(&mut w, 1, 64);
    for _ in 0..TICKS_PER_SECOND {
        w.advance_calendar().unwrap();
    }
    let actors = w.player_actors();
    let sender = w.players[&1].connection.tx.clone();
    for seq in 0..38 {
        sender.try_send(ServerMessage::Pong { seq }).unwrap();
    }
    assert_eq!(sender.capacity(), 26);
    assert!(w.queue_frame(1, &actors, true).is_err());
    assert_eq!(sender.capacity(), 26);
    assert!(w.players[&1].view.ground_state.is_none());
    assert_eq!(peer.try_recv().unwrap(), ServerMessage::Pong { seq: 0 });
    w.queue_frame(1, &actors, true).unwrap();
    assert_eq!(sender.capacity(), 0);
    for seq in 1..38 {
        assert_eq!(peer.try_recv().unwrap(), ServerMessage::Pong { seq });
    }
    assert_eq!(peer.try_recv().unwrap(), w.clock_sync());
    let state = w.players[&1].view.ground_state.unwrap();
    assert_eq!(state.total, MAX_ITEMS);
    for (i, expected) in w.ground.items_for_test().chunks(PAGE_SIZE).enumerate() {
        let ServerMessage::GroundPage(page) = peer.try_recv().unwrap() else {
            panic!("missing page {i}")
        };
        page.validate_for(state, i * PAGE_SIZE, w.registry).unwrap();
        assert_eq!(page.rows(), expected);
    }
    let frame = received(&mut peer);
    assert_eq!(frame.frontier.tick, state.tick);
    assert_eq!(frame.ground, GroundUpdate::Paged { total: MAX_ITEMS });
}
