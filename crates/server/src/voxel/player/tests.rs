use super::*;
use exa_protocol::frontier::ground::{GroundUpdate, INLINE_LIMIT};

const UUID: [u8; 16] = [17; 16];

fn login(w: &mut VoxelWorld, id: u32) -> mpsc::Receiver<ServerMessage> {
    let (tx, rx) = mpsc::channel(128);
    w.register_profile(id, UUID, format!("visitor-{id}"), tx)
        .unwrap();
    rx
}

fn next_frame(
    w: &mut VoxelWorld,
    rx: &mut mpsc::Receiver<ServerMessage>,
) -> exa_protocol::frontier::world::WorldFrame {
    w.tick();
    loop {
        if let ServerMessage::World3d(frame) = rx.try_recv().unwrap() {
            return *frame;
        }
    }
}

#[test]
fn blocked_sandbox_respawn_discards_controls_without_acking_or_reusing_them() {
    let mut w = VoxelWorld::fixture(1);
    w.npcs.clear();
    let mut rx = login(&mut w, 1);
    w.chat(1, "/fly".into()).unwrap();
    let pickup = PlayerInput {
        pickup: true,
        yaw: 1.,
        ..Default::default()
    };
    w.input_for_life(1, 0, 1, PlayerInput::default()).unwrap();
    w.input_for_life(1, 0, 2, pickup).unwrap();
    assert_eq!(next_frame(&mut w, &mut rx).snapshot.seq, 1);
    let p = w.players.get_mut(&1).unwrap();
    assert!(p.actions.flying && !p.actions.command_log.is_empty());
    p.actions.container_error = "old action".into();
    let token = p.actions.sight_token.clone();
    p.hurt(injury::Damage::OutOfWorld);
    let sites = std::mem::take(&mut w.spawn_sites);
    let blocked = next_frame(&mut w, &mut rx).snapshot;
    assert_eq!((blocked.hp, blocked.seq, blocked.flying), (0, 1, false));
    assert!(blocked.container_error.is_empty() && blocked.log.is_empty());
    assert!(!std::sync::Arc::ptr_eq(
        &token,
        &w.players[&1].actions.sight_token
    ));
    w.input(1, 3, pickup).unwrap();
    w.spawn_sites = sites;
    w.ground.items_for_test_mut()[0].position = w.spawn_position(1).unwrap();
    let spawned = next_frame(&mut w, &mut rx).snapshot;
    assert_eq!((spawned.hp, spawned.seq), (100, 1));
    assert_eq!(next_frame(&mut w, &mut rx).snapshot.seq, 1);
    assert_eq!(w.ground.items_for_test().clone().len(), 1);
    assert!(w.input(1, 3, pickup).is_err());
    w.input_for_life(1, 0, 4, pickup).unwrap();
    let fresh = next_frame(&mut w, &mut rx).snapshot;
    assert_eq!(fresh.seq, 4);
    assert!(w.ground.items_for_test().is_empty());
    assert_eq!(fresh.inventory.len(), 1);
}

#[test]
fn succession_continues_subscriptions_and_request_order_but_login_rebuilds_them() {
    let mut w = VoxelWorld::fixture(2);
    w.mode = GameMode::Survival;
    w.npcs.clear();
    let total = INLINE_LIMIT + 1;
    let item = w.ground.items_for_test_mut().pop().unwrap();
    w.ground.replace_items(
        (1..=total)
            .map(|id| GroundItem3d {
                id: id as u32,
                ..item.clone()
            })
            .collect(),
    );
    let mut rx = login(&mut w, 1);
    let (tx, mut far) = mpsc::channel(2);
    w.attach_distant_sender(1, tx).unwrap();
    let credit = w.pace_terrain(1);
    let initial = next_frame(&mut w, &mut rx);
    assert_eq!(initial.ground, GroundUpdate::Paged { total });
    let column = column_at(initial.snapshot.body.position);
    assert_eq!(credit.available(), 0);
    w.stream_distant();
    assert_eq!(
        far.try_recv().unwrap(),
        ServerMessage::DistantView {
            epoch: 1,
            center: column
        }
    );

    let cancel = |request_id| EquipmentCommand::CancelPipe { request_id };
    w.equipment_command(1, cancel(5));
    assert!(matches!(
        rx.try_recv(),
        Ok(ServerMessage::PipeRouteReply(_))
    ));
    w.players
        .get_mut(&1)
        .unwrap()
        .hurt(injury::Damage::OutOfWorld);
    let dead = next_frame(&mut w, &mut rx);
    assert!(dead.frontier.private.is_none());
    assert_eq!(
        dead.ground,
        GroundUpdate::Delta {
            base_tick: initial.frontier.tick,
            before: total,
            removed: vec![]
        }
    );
    w.new_character(1, 1);
    let view = &w.players[&1].view;
    assert!(view.sent_columns.contains(&column));
    assert_eq!(view.industry_columns, view.sent_columns);
    assert_eq!(view.industry_revision, Some(w.industry.revision()));
    w.stream_distant();
    assert!(far.is_empty());
    w.equipment_command(1, cancel(4));
    let ServerMessage::PipeRouteReply(old) = rx.try_recv().unwrap() else {
        panic!("missing replay rejection")
    };
    assert_eq!(old.stage, PipeRouteStage::Rejected);
    let fresh = next_frame(&mut w, &mut rx);
    assert_eq!(fresh.frontier.private.unwrap().generation, 2);
    assert_eq!(
        fresh.ground,
        GroundUpdate::Delta {
            base_tick: dead.frontier.tick,
            before: total,
            removed: vec![]
        }
    );

    w.unregister_player(1);
    assert!(rx.is_closed() && far.is_closed());
    let mut rx = login(&mut w, 2);
    let p = &w.players[&2];
    assert_eq!(p.character.life.generation, 2);
    assert!(p.view.sent_columns.is_empty() && p.view.industry_columns.is_empty());
    assert!(p.view.ground_state.is_none() && p.view.industry_revision.is_none());
    let new_credit = w.pace_terrain(2);
    credit.grant(1);
    assert_eq!(new_credit.available(), terrain_budget::COLUMN);
    let (tx, mut far) = mpsc::channel(2);
    w.attach_distant_sender(2, tx).unwrap();
    w.stream_distant();
    assert_eq!(
        far.try_recv().unwrap(),
        ServerMessage::DistantView {
            epoch: 1,
            center: column
        }
    );
    w.equipment_command(2, cancel(1));
    let ServerMessage::PipeRouteReply(reply) = rx.try_recv().unwrap() else {
        panic!("missing new session reply")
    };
    assert_eq!(reply.stage, PipeRouteStage::Cancelled);
    let login = next_frame(&mut w, &mut rx);
    assert_eq!(login.ground, GroundUpdate::Paged { total });
    assert_eq!(
        login.snapshot.inventory.slots,
        fresh.snapshot.inventory.slots
    );
}
