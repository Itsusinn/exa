use super::{receive, submit};
use crate::network::commands::{
    apply_player, channel, login, Checkpoints, Command, DesignService, Login, VoxelWorld,
    LIVE_CAPACITY,
};
use crate::voxel::{distant::FAR_QUEUE_CAPACITY, ProfileRejection};
use anyhow::Result;
use exa_protocol::{
    ClientMessage, DistillationCommand, DistillationStatus, GameMode, InventoryCommand,
    PlayerInput, ServerMessage,
};
use tokio::sync::oneshot;

const UUID: [u8; 16] = [17; 16];

fn connect(
    world: &mut VoxelWorld,
    designer: &mut DesignService,
    saves: &mut Checkpoints,
) -> Result<Login> {
    let (reply, mut response) = oneshot::channel();
    Command::Login {
        name: "Builder".into(),
        uuid: UUID,
        reply,
    }
    .apply(world, designer, saves);
    response.try_recv()?
}

fn has_design_session(designer: &mut DesignService, id: u32) -> bool {
    designer
        .command(id, DistillationCommand::Cancel { request_id: 99 })
        .is_some()
}

#[tokio::test]
async fn dropped_mailbox_waiters_skip_login_but_still_apply_ping_and_logout() -> Result<()> {
    let mut world = VoxelWorld::paged_login_fixture();
    let mut designer = DesignService::default();
    let mut saves = Checkpoints::default();
    let (commands, mut inbox) = channel();

    // Receiving the command drops the losing request future before apply.
    let command = tokio::select! {
        command = inbox.recv() => command.unwrap(),
        _ = commands.login("Builder".into(), UUID) => panic!("unexpected login reply"),
    };
    command.apply(&mut world, &mut designer, &mut saves);
    assert_eq!(world.player_count(), 0);
    assert!(!has_design_session(&mut designer, 1));
    assert!(!saves.ready());

    let mut session = connect(&mut world, &mut designer, &mut saves)?;
    assert_eq!(session.id, 1);
    assert!(matches!(
        session.initial.as_slice(),
        [
            ServerMessage::Welcome3d { player_id: 1, .. },
            ServerMessage::ClockSync {
                mode: GameMode::Survival,
                ..
            },
            ServerMessage::ItemCatalog(_),
            ServerMessage::RecipeCatalog(_),
        ]
    ));
    assert_eq!(session.live.capacity(), LIVE_CAPACITY);
    assert_eq!(session.distant.capacity(), FAR_QUEUE_CAPACITY);
    assert!(has_design_session(&mut designer, 1));
    assert!(!saves.ready());

    world.retire_command_viewer();
    for message in [ClientMessage::Ping { seq: 7 }, ClientMessage::Logout] {
        let command = tokio::select! {
            command = inbox.recv() => command.unwrap(),
            _ = commands.player(session.id, message) => panic!("unexpected player reply"),
        };
        command.apply(&mut world, &mut designer, &mut saves);
    }
    assert_eq!(session.live.try_recv()?, ServerMessage::Pong { seq: 7 });
    assert!(session.live.is_closed() && session.distant.is_closed());
    assert_eq!(
        session.disconnected.try_recv(),
        Err(oneshot::error::TryRecvError::Closed)
    );
    assert_eq!(world.player_count(), 0);
    assert!(!has_design_session(&mut designer, 1));
    assert!(saves.ready());
    Ok(())
}

#[test]
fn undelivered_registration_rolls_back_only_a_successful_login() -> Result<()> {
    let mut world = VoxelWorld::paged_login_fixture();
    let mut designer = DesignService::default();
    let mut saves = Checkpoints::default();
    let (reply, response) = oneshot::channel();
    let session = login::register(&mut world, &mut designer, "Builder".into(), UUID)?;
    assert_eq!(session.id, 1);
    assert!(has_design_session(&mut designer, 1));

    let (duplicate, abandoned) = oneshot::channel();
    let rejected = login::register(&mut world, &mut designer, "Other".into(), UUID);
    assert!(matches!(
        rejected
            .as_ref()
            .err()
            .and_then(|error| error.downcast_ref::<ProfileRejection>()),
        Some(ProfileRejection::AlreadyOnline)
    ));
    drop(abandoned);
    login::publish(&mut world, &mut designer, &mut saves, duplicate, rejected);
    assert_eq!(world.player_count(), 1);
    assert!(has_design_session(&mut designer, 1));
    assert!(!has_design_session(&mut designer, 2));
    assert!(!saves.ready());

    drop(response);
    login::publish(&mut world, &mut designer, &mut saves, reply, Ok(session));
    assert_eq!(world.player_count(), 0);
    assert!(!has_design_session(&mut designer, 1));
    assert!(saves.ready());
    let next = connect(&mut world, &mut designer, &mut saves)?;
    assert_eq!(next.id, 3);
    assert!(world.matches_life(next.id, 1));
    Ok(())
}

#[tokio::test]
async fn logout_revokes_design_and_repeated_logout_leaves_reconnect_intact() -> Result<()> {
    let mut world = VoxelWorld::new(12345)?;
    let mut designer = DesignService::default();
    let mut saves = Checkpoints::default();
    let mut first = connect(&mut world, &mut designer, &mut saves)?;
    assert!(matches!(
        first.initial.as_slice(),
        [
            ServerMessage::Welcome3d { player_id: 1, .. },
            ServerMessage::ClockSync {
                mode: GameMode::Sandbox,
                ..
            },
            ServerMessage::ItemCatalog(_),
        ]
    ));
    let calculate = DistillationCommand::Calculate {
        request_id: 1,
        spec: Default::default(),
    };
    assert_eq!(
        designer
            .command(first.id, calculate.clone())
            .unwrap()
            .status,
        DistillationStatus::Running
    );
    assert!(!saves.ready());
    apply_player(
        &mut world,
        &mut designer,
        &mut saves,
        first.id,
        ClientMessage::Logout,
    )?;
    assert!(saves.ready());
    assert!(designer.command(first.id, calculate).is_none());
    assert!(first.live.is_closed() && first.distant.is_closed());
    assert_eq!(
        first.disconnected.try_recv(),
        Err(oneshot::error::TryRecvError::Closed)
    );
    assert_eq!(world.player_count(), 0);

    let mut saves = Checkpoints::default();
    let mut next = connect(&mut world, &mut designer, &mut saves)?;
    assert_ne!(next.id, first.id);
    assert!(!saves.ready());
    apply_player(
        &mut world,
        &mut designer,
        &mut saves,
        first.id,
        ClientMessage::Logout,
    )?;
    assert!(saves.ready());
    assert_eq!(world.player_count(), 1);
    assert!(has_design_session(&mut designer, next.id));
    assert!(!next.distant.is_closed());
    world.send_required(next.id, ServerMessage::Pong { seq: 9 });
    assert_eq!(next.live.try_recv()?, ServerMessage::Pong { seq: 9 });
    designer.shutdown().await;
    Ok(())
}

#[test]
fn dead_and_stale_inputs_advance_receive_order_without_acknowledging_execution() -> Result<()> {
    let (mut world, mut peer, _) = VoxelWorld::seat_command_fixture();
    let input = |generation, seq| ClientMessage::Input3d {
        generation,
        seq,
        input: PlayerInput::default(),
    };
    let select =
        |generation, slot| ClientMessage::Inventory(generation, InventoryCommand::Select { slot });
    world.retire_command_viewer();
    let oversized = ClientMessage::Chat3d {
        text: "x".repeat(513),
    };
    submit(&mut world, oversized.clone())?;
    submit(&mut world, input(1, 1))?;
    submit(&mut world, ClientMessage::NewCharacter { generation: 2 })?;
    assert!(world.awaiting_successor(1));
    submit(&mut world, ClientMessage::NewCharacter { generation: 1 })?;
    assert!(world.matches_life(1, 2));
    assert!(submit(&mut world, oversized).is_err());
    submit(&mut world, input(1, 2))?;
    assert!(submit(&mut world, input(2, 2))
        .unwrap_err()
        .to_string()
        .contains("out-of-order"));
    submit(&mut world, select(2, 4))?;
    submit(&mut world, select(1, 5))?;
    world.tick();
    let frame = receive(&mut peer);
    assert_eq!(frame.snapshot.seq, 0);
    assert_eq!(frame.snapshot.inventory.selected, 4);
    submit(&mut world, input(2, 3))?;
    world.tick();
    assert_eq!(receive(&mut peer).snapshot.seq, 3);
    Ok(())
}
