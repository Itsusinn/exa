//! QUIC tasks own only this bounded mailbox and their streams. Every connection
//! waits for its last command's outcome before submitting the next one.
use super::{checkpoint::Checkpoints, distillation::DesignService, VoxelWorld};
use anyhow::{Context, Result};
use exa_protocol::{ClientMessage, GameMode, ServerMessage};
use std::sync::Arc;
use tokio::sync::{mpsc, oneshot, Mutex};

const CAPACITY: usize = 64;
const LIVE_CAPACITY: usize = 64;

/// Production borrows the world exclusively for the entire server lifetime.
/// Integration tests can pause or inspect that same loop through the shared adapter.
pub(super) enum World<'a> {
    Exclusive(&'a mut VoxelWorld),
    Shared(Arc<Mutex<VoxelWorld>>),
}

impl World<'_> {
    pub(super) async fn with<R>(&mut self, operation: impl FnOnce(&mut VoxelWorld) -> R) -> R {
        match self {
            Self::Exclusive(world) => operation(world),
            Self::Shared(world) => operation(&mut *world.lock().await),
        }
    }
}

pub(super) struct Login {
    pub terrain_budget: crate::voxel::terrain_budget::TerrainBudget,
    pub id: u32,
    pub initial: Vec<ServerMessage>,
    pub disconnected: oneshot::Receiver<()>,
    pub live: mpsc::Receiver<ServerMessage>,
    pub distant: mpsc::Receiver<ServerMessage>,
}

pub(super) enum Command {
    Login {
        name: String,
        uuid: [u8; 16],
        reply: oneshot::Sender<Result<Login>>,
    },
    Player {
        id: u32,
        message: ClientMessage,
        reply: oneshot::Sender<Result<()>>,
    },
}

#[derive(Clone)]
pub(super) struct Commands(mpsc::Sender<Command>);

pub(super) fn channel() -> (Commands, mpsc::Receiver<Command>) {
    let (tx, rx) = mpsc::channel(CAPACITY);
    (Commands(tx), rx)
}

impl Commands {
    async fn request<T>(
        &self,
        build: impl FnOnce(oneshot::Sender<Result<T>>) -> Command,
    ) -> Result<T> {
        let (reply, result) = oneshot::channel();
        self.0
            .send(build(reply))
            .await
            .map_err(|_| anyhow::anyhow!("authority stopped"))?;
        result.await.context("authority dropped command")?
    }

    pub(super) async fn login(&self, name: String, uuid: [u8; 16]) -> Result<Login> {
        self.request(|reply| Command::Login { name, uuid, reply })
            .await
    }

    pub(super) async fn player(&self, id: u32, message: ClientMessage) -> Result<()> {
        self.request(|reply| Command::Player { id, message, reply })
            .await
    }
}

impl Command {
    pub(super) fn apply(
        self,
        world: &mut VoxelWorld,
        designer: &mut DesignService,
        saves: &mut Checkpoints,
    ) {
        match self {
            Self::Login { name, uuid, reply } => {
                if reply.is_closed() {
                    return;
                }
                let id = world.allocate_player_id();
                let (tx, live) = mpsc::channel(LIVE_CAPACITY);
                let (far_tx, distant) = mpsc::channel(crate::voxel::distant::FAR_QUEUE_CAPACITY);
                let result = (|| {
                    // Validate the embedded rows before registering any player. Keep
                    // login traffic out of the bounded live and distant queues.
                    let recipes = (world.mode() == GameMode::Survival)
                        .then(crate::recipes::practice_table)
                        .transpose()?;
                    let rotation = world.register_profile(id, uuid, name, tx)?;
                    if let Err(error) = world.attach_distant_sender(id, far_tx) {
                        world.unregister_player(id);
                        return Err(error);
                    }
                    let mut initial = vec![
                        ServerMessage::Welcome3d {
                            player_id: id,
                            seed: world.world_seed,
                            rotation,
                        },
                        world.clock_sync(),
                        ServerMessage::ItemCatalog(world.registry.clone()),
                    ];
                    if let Some(table) = recipes {
                        initial.push(ServerMessage::RecipeCatalog(table.into()));
                    }
                    designer.register(id);
                    Ok(Login {
                        terrain_budget: world.pace_terrain(id),
                        disconnected: world.watch_disconnect(id),
                        id,
                        initial,
                        live,
                        distant,
                    })
                })();
                if let Err(Ok(_)) = reply.send(result) {
                    designer.unregister(id);
                    world.unregister_player(id);
                    saves.request();
                }
            }
            Self::Player { id, message, reply } => {
                let _ = reply.send(apply_player(world, designer, saves, id, message));
            }
        }
    }
}

fn apply_player(
    world: &mut VoxelWorld,
    designer: &mut DesignService,
    saves: &mut Checkpoints,
    id: u32,
    message: ClientMessage,
) -> Result<()> {
    if world.awaiting_successor(id)
        && !matches!(
            message,
            ClientMessage::NewCharacter { .. }
                | ClientMessage::Input3d { .. }
                | ClientMessage::Ping { .. }
                | ClientMessage::Logout
        )
    {
        return Ok(());
    }
    match &message {
        ClientMessage::Inventory(g, ..)
        | ClientMessage::Container(g, ..)
        | ClientMessage::Equipment(g, ..)
        | ClientMessage::EditBlock(g, ..)
            if !world.matches_life(id, *g) =>
        {
            return Ok(())
        }
        _ => {}
    }
    match message {
        ClientMessage::Vehicle(request) => world.vehicle_command(id, request),
        ClientMessage::Community(request) => world.community_command(id, request),
        ClientMessage::Tracking(request) => world.tracking_request(id, request)?,
        ClientMessage::Needs(request) => world.needs_request(id, request),
        ClientMessage::Craft(request) => world.craft_request(id, request),
        ClientMessage::NewCharacter { generation } => world.new_character(id, generation),
        ClientMessage::Input3d {
            generation,
            seq,
            input,
        } => world.input_for_life(id, generation, seq, input)?,
        ClientMessage::Chat3d { text } => world.chat(id, text)?,
        ClientMessage::Container(_, command) => world.container_command(id, command),
        ClientMessage::Inventory(_, command) => world.inventory_command(id, command),
        ClientMessage::EditBlock(_, command) => world.edit_block(id, command),
        ClientMessage::Equipment(_, command) => world.equipment_command(id, command),
        ClientMessage::Distillation(command) => {
            if let Some(answer) = designer.command(id, command) {
                world.send_required(id, ServerMessage::Distillation(answer));
            }
        }
        ClientMessage::Logout => {
            designer.unregister(id);
            world.unregister_player(id);
            saves.request();
        }
        ClientMessage::Ping { seq } => world.send_required(id, ServerMessage::Pong { seq }),
        ClientMessage::Login { .. } => {}
    }
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;
    use exa_protocol::PlayerInput;

    #[tokio::test]
    async fn ordered_commands_report_errors_and_drain_logout_on_shutdown() {
        let mut world = VoxelWorld::new(12345).unwrap();
        let id = world.allocate_player_id();
        let (tx, _rx) = mpsc::channel(64);
        world.register_player(id, tx).unwrap();
        let (commands, mut inbox) = channel();
        let connection = tokio::spawn(async move {
            for (seq, duplicate) in [(1, false), (1, true), (2, false)] {
                let input = ClientMessage::Input3d {
                    generation: 0,
                    seq,
                    input: PlayerInput::default(),
                };
                let result = commands.player(id, input).await;
                if duplicate {
                    assert!(result.unwrap_err().to_string().contains("out-of-order"));
                } else {
                    result.unwrap();
                }
            }
            commands.player(id, ClientMessage::Logout).await.unwrap();
        });
        let mut designer = DesignService::default();
        let mut saves = Checkpoints::default();
        let mut processed = 0;
        while let Some(command) = inbox.recv().await {
            command.apply(&mut world, &mut designer, &mut saves);
            processed += 1;
        }
        connection.await.unwrap();
        assert_eq!(processed, 4);
        assert!(saves.ready());
        assert_eq!(world.player_count(), 0);
    }

    #[tokio::test]
    async fn stalled_authority_bounds_mailbox_and_wakes_senders_on_close() {
        let (commands, inbox) = channel();
        for _ in 0..CAPACITY {
            let (reply, _result) = oneshot::channel();
            assert!(commands
                .0
                .try_send(Command::Player {
                    id: 1,
                    message: ClientMessage::Logout,
                    reply,
                })
                .is_ok());
        }
        assert_eq!(commands.0.capacity(), 0);
        let waiter = tokio::spawn(async move { commands.player(1, ClientMessage::Logout).await });
        tokio::task::yield_now().await;
        assert!(!waiter.is_finished());
        drop(inbox);
        assert!(waiter.await.unwrap().is_err());
    }

    use exa_protocol::{
        community::{Action, Request},
        frontier::{private::PageRequest, world::WorldFrame},
        vehicle::{VehicleAction, VehicleRequest},
    };

    fn submit(w: &mut VoxelWorld, message: ClientMessage) -> Result<()> {
        let bytes = rmp_serde::to_vec(&message)?;
        let (reply, mut result) = oneshot::channel();
        Command::Player {
            id: 1,
            message: rmp_serde::from_slice(&bytes)?,
            reply,
        }
        .apply(
            w,
            &mut DesignService::default(),
            &mut Checkpoints::default(),
        );
        result.try_recv().unwrap()
    }

    fn vehicle(request_id: u64, action: VehicleAction) -> VehicleRequest {
        VehicleRequest {
            player_id: 1,
            generation: 1,
            request_id,
            yaw: 0.,
            pitch: -0.4,
            action,
        }
    }

    fn requests(player_id: u32, generation: u32, request_id: u64) -> [ClientMessage; 3] {
        [
            ClientMessage::Vehicle(VehicleRequest {
                player_id,
                generation,
                ..vehicle(request_id, VehicleAction::Close)
            }),
            ClientMessage::Community(Request {
                player_id,
                generation,
                request_id,
                yaw: 0.,
                pitch: 0.,
                action: Action::View { id: 0x8200_0001 },
            }),
            ClientMessage::Tracking(PageRequest {
                player_id,
                generation,
                request_id,
                after: None,
            }),
        ]
    }

    fn receive(rx: &mut mpsc::Receiver<ServerMessage>) -> WorldFrame {
        let ServerMessage::World3d(frame) = rx.try_recv().unwrap() else {
            panic!("missing world")
        };
        assert!(rx.is_empty());
        *frame
    }

    #[test]
    fn authenticated_streams_reject_spoof_stale_life_and_replay_and_isolate_receipts() {
        let (mut w, mut owner, _) = VoxelWorld::seat_command_fixture();
        let (tx, mut observer) = mpsc::channel(4);
        w.register_profile(2, [22; 16], "observer".into(), tx)
            .unwrap();
        for (player, life, ticket) in [(2, 1, 80), (1, 2, 81), (1, 1, 7), (1, 1, 6)] {
            for message in requests(player, life, ticket) {
                submit(&mut w, message).unwrap();
            }
        }
        w.tick();
        let a = receive(&mut owner);
        let b = receive(&mut observer);
        assert_eq!(a.frontier.tick, b.frontier.tick);
        assert_eq!(a.frontier.scene, b.frontier.scene);
        let mine = a.frontier.private.unwrap();
        let other = b.frontier.private.unwrap();
        assert_eq!((mine.player_id, mine.generation), (1, 1));
        assert_eq!(mine.tracking.request_id, 7);
        let receipt = mine.receipt.unwrap();
        assert_eq!(receipt.request_id, 7);
        assert!(!receipt.success);
        let result = mine.vehicle_result.unwrap();
        assert!(result.success);
        assert_eq!(result.request_id, 7);
        assert_eq!((other.player_id, other.tracking.request_id), (2, 0));
        assert!(other.receipt.is_none() && other.vehicle_result.is_none());

        w.retire_command_viewer();
        for message in requests(1, 1, 8) {
            submit(&mut w, message).unwrap();
        }
        w.tick();
        assert!(receive(&mut owner).frontier.private.is_none());
        receive(&mut observer);
        submit(&mut w, ClientMessage::NewCharacter { generation: 1 }).unwrap();
        for message in requests(1, 1, 9) {
            submit(&mut w, message).unwrap();
        }
        w.tick();
        let fresh = receive(&mut owner).frontier.private.unwrap();
        assert_eq!((fresh.generation, fresh.tracking.request_id), (2, 0));
        assert!(fresh.receipt.is_none() && fresh.vehicle_result.is_none());
        w.remove_command_roster();
        let [_, _, tracking] = requests(1, 2, 1);
        assert!(submit(&mut w, tracking)
            .unwrap_err()
            .to_string()
            .contains("roster binding"));
    }

    #[test]
    fn sandbox_does_not_admit_survival_commands() {
        let mut w = VoxelWorld::new(12345).unwrap();
        let (tx, mut rx) = mpsc::channel(4);
        w.register_profile(1, [1; 16], "sandbox".into(), tx)
            .unwrap();
        for message in requests(1, 1, 1) {
            submit(&mut w, message).unwrap();
        }
        assert!(w.vehicle_result(1).is_none() && w.community_receipt(1).is_none());
        w.tick();
        let frame = receive(&mut rx);
        assert!(frame.snapshot.survival.is_none() && frame.frontier.private.is_none());
    }

    #[test]
    fn vehicle_mailbox_board_and_leave_clear_pending_controls_without_false_ack() {
        let (mut w, mut rx, target) = VoxelWorld::seat_command_fixture();
        let input = |seq| ClientMessage::Input3d {
            generation: 1,
            seq,
            input: PlayerInput {
                forward: 1.,
                ..Default::default()
            },
        };
        let inspect = vehicle(1, VehicleAction::Inspect { id: 1 });
        let board = vehicle(2, VehicleAction::Board { target });
        let leave = vehicle(3, VehicleAction::Leave { id: 1 });
        submit(&mut w, ClientMessage::Vehicle(inspect)).unwrap();
        assert!(w.vehicle_result(1).unwrap().success);
        submit(&mut w, input(1)).unwrap();
        submit(&mut w, ClientMessage::Vehicle(board)).unwrap();
        w.tick();
        let seated = receive(&mut rx);
        assert_eq!(seated.snapshot.seq, 0);
        let row = seated.frontier.scene.vehicle(1).unwrap();
        assert_eq!(row.driver.unwrap().player_id, 1);
        assert_eq!(row.speed_mm_s, 0);
        assert!(
            seated
                .frontier
                .private
                .unwrap()
                .vehicle_result
                .unwrap()
                .success
        );
        submit(&mut w, input(2)).unwrap();
        submit(&mut w, ClientMessage::Vehicle(leave)).unwrap();
        submit(&mut w, ClientMessage::Vehicle(board)).unwrap();
        w.tick();
        let walking = receive(&mut rx);
        assert_eq!(walking.snapshot.seq, 0);
        assert_ne!(
            walking.snapshot.body.position,
            seated.snapshot.body.position
        );
        assert!(walking.frontier.scene.vehicle(1).unwrap().driver.is_none());
        let result = walking.frontier.private.unwrap().vehicle_result.unwrap();
        assert!(result.success && result.request_id == 3);
        submit(&mut w, input(3)).unwrap();
        w.tick();
        assert_eq!(receive(&mut rx).snapshot.seq, 3);
    }

    #[test]
    fn full_design_reply_queue_disconnects_only_its_owner() -> Result<()> {
        let mut w = VoxelWorld::new(12345)?;
        let mut designer = DesignService::default();
        let mut saves = Checkpoints::default();
        let (tx, mut rx) = mpsc::channel(1);
        w.register_player(1, tx)?;
        designer.register(1);
        let (tx, mut other) = mpsc::channel(1);
        w.register_player(2, tx)?;
        let cancel = ClientMessage::Distillation(exa_protocol::DistillationCommand::Cancel {
            request_id: 5,
        });
        apply_player(&mut w, &mut designer, &mut saves, 1, cancel.clone())?;
        apply_player(&mut w, &mut designer, &mut saves, 1, cancel)?;
        assert!(rx.is_closed());
        let ServerMessage::Distillation(answer) = rx.try_recv()? else {
            panic!("missing design rejection")
        };
        assert_eq!(answer.request_id, 5);
        assert_eq!(answer.status, exa_protocol::DistillationStatus::Rejected);
        w.tick();
        assert!(matches!(other.try_recv()?, ServerMessage::World3d(_)));
        Ok(())
    }

    #[tokio::test]
    async fn quic_saturated_pipe_reply_interrupts_blocked_writer_and_drains_logout() -> Result<()> {
        use super::super::{handle_connection, make_server_endpoint, write_frame};
        use quinn::{ClientConfig, Endpoint, TransportConfig};
        use std::time::Duration;

        tokio::time::timeout(Duration::from_secs(10), async {
            let (server, cert) = make_server_endpoint("127.0.0.1:0".parse()?)?;
            let mut roots = rustls::RootCertStore::empty();
            roots.add(cert.into())?;
            let mut peer = Endpoint::client("127.0.0.1:0".parse()?)?;
            let mut config = ClientConfig::with_root_certificates(Arc::new(roots))?;
            let mut transport = TransportConfig::default();
            // Even the first frame header cannot fit. No sleeps or races with
            // the writer draining the live queue while we fill it.
            transport.stream_receive_window(1u32.into());
            config.transport_config(Arc::new(transport));
            peer.set_default_client_config(config);
            let (remote, local) =
                tokio::try_join!(peer.connect(server.local_addr()?, "localhost")?, async {
                    server.accept().await.unwrap().await
                })?;
            let (mut tx, mut rx) = remote.open_bi().await?;
            let login = ClientMessage::Login {
                version: exa_protocol::PROTOCOL_VERSION,
                player_name: "Builder".into(),
                player_uuid: [11; 16],
            };
            write_frame(&mut tx, &rmp_serde::to_vec(&login)?).await?;
            let (commands, mut inbox) = channel();
            let authority = async {
                let mut w = VoxelWorld::new(12345)?;
                let mut designer = DesignService::default();
                let mut saves = Checkpoints::default();
                inbox
                    .recv()
                    .await
                    .unwrap()
                    .apply(&mut w, &mut designer, &mut saves);
                rx.read_exact(&mut [0; 1]).await?;
                for seq in 0..LIVE_CAPACITY as u32 {
                    w.send_required(1, ServerMessage::Pong { seq });
                }
                assert_eq!(w.player_count(), 1);
                w.equipment_command(
                    1,
                    exa_protocol::EquipmentCommand::CancelPipe { request_id: 1 },
                );
                assert_eq!(w.player_count(), 0);
                let logout = inbox.recv().await.unwrap();
                assert!(matches!(
                    &logout,
                    Command::Player {
                        id: 1,
                        message: ClientMessage::Logout,
                        ..
                    }
                ));
                logout.apply(&mut w, &mut designer, &mut saves);
                assert!(saves.ready());
                assert!(inbox.recv().await.is_none());
                assert!(matches!(
                    remote.closed().await,
                    quinn::ConnectionError::ApplicationClosed(_)
                ));
                Ok::<_, anyhow::Error>(())
            };
            tokio::try_join!(handle_connection(local, commands), authority)?;
            Ok::<_, anyhow::Error>(())
        })
        .await?
    }

    #[tokio::test]
    async fn quic_v37_rejects_legacy_then_pages_and_logs_out_on_tracking_error() -> Result<()> {
        use super::super::{handle_connection, make_server_endpoint, read_frame, write_frame};
        use exa_protocol::frontier::ground::{GroundUpdate, MAX_ITEMS, MAX_PAGES};
        use quinn::{ClientConfig, Endpoint};
        use std::time::Duration;
        tokio::time::timeout(Duration::from_secs(30), async {
            let (server, cert) = make_server_endpoint("127.0.0.1:0".parse()?)?;
            let mut roots = rustls::RootCertStore::empty();
            roots.add(cert.into())?;
            let mut peer = Endpoint::client("127.0.0.1:0".parse()?)?;
            peer.set_default_client_config(ClientConfig::with_root_certificates(Arc::new(roots))?);
            assert_eq!(exa_protocol::PROTOCOL_VERSION, 37);
            for version in [36, 37] {
                let (remote, local) =
                    tokio::try_join!(peer.connect(server.local_addr()?, "localhost")?, async {
                        server.accept().await.unwrap().await
                    })?;
                let (mut tx, mut rx) = remote.open_bi().await?;
                let login = ClientMessage::Login {
                    version,
                    player_name: "Viewer".into(),
                    player_uuid: [42; 16],
                };
                write_frame(&mut tx, &rmp_serde::to_vec(&login)?).await?;
                let (commands, mut inbox) = channel();
                let handler = handle_connection(local, commands);
                if version == 36 {
                    assert!(handler
                        .await
                        .unwrap_err()
                        .to_string()
                        .contains("protocol version mismatch"));
                    assert!(inbox.recv().await.is_none());
                    continue;
                }
                let authority = async {
                    let mut w = VoxelWorld::paged_login_fixture();
                    let mut designer = DesignService::default();
                    let mut saves = Checkpoints::default();
                    // Real login and dispatch. Control the tick boundary deterministically.
                    for _ in 0..4 {
                        inbox
                            .recv()
                            .await
                            .unwrap()
                            .apply(&mut w, &mut designer, &mut saves);
                    }
                    w.tick();
                    assert_eq!(w.player_count(), 1);
                    w.remove_command_roster();
                    let bad = inbox.recv().await.unwrap();
                    assert!(matches!(
                        &bad,
                        Command::Player {
                            id: 1,
                            message: ClientMessage::Tracking(_),
                            ..
                        }
                    ));
                    bad.apply(&mut w, &mut designer, &mut saves);
                    let logout = inbox.recv().await.unwrap();
                    assert!(matches!(
                        &logout,
                        Command::Player {
                            id: 1,
                            message: ClientMessage::Logout,
                            ..
                        }
                    ));
                    logout.apply(&mut w, &mut designer, &mut saves);
                    assert_eq!(w.player_count(), 0);
                    assert!(saves.ready());
                    assert!(inbox.recv().await.is_none());
                };
                let client = async {
                    for msg in requests(1, 1, 7) {
                        write_frame(&mut tx, &rmp_serde::to_vec(&msg)?).await?;
                    }
                    let mut pages = 0;
                    let mut rows = 0;
                    let mut welcomed = false;
                    loop {
                        let message: ServerMessage =
                            rmp_serde::from_slice(&read_frame(&mut rx).await?)?;
                        match message {
                            ServerMessage::Welcome3d { player_id, .. } => {
                                assert_eq!(player_id, 1);
                                welcomed = true;
                            }
                            ServerMessage::GroundPage(page) => {
                                assert!(welcomed);
                                for row in page.rows() {
                                    assert_eq!(row.id as usize, MAX_ITEMS - rows);
                                    rows += 1;
                                }
                                pages += 1;
                            }
                            ServerMessage::World3d(frame) => {
                                assert_eq!((pages, rows), (MAX_PAGES, MAX_ITEMS));
                                assert_eq!(frame.ground, GroundUpdate::Paged { total: MAX_ITEMS });
                                assert!(frame.snapshot.items.is_empty());
                                let view = frame.frontier.private.unwrap();
                                assert_eq!((view.player_id, view.tracking.request_id), (1, 7));
                                assert_eq!(view.receipt.unwrap().request_id, 7);
                                assert_eq!(view.vehicle_result.unwrap().request_id, 7);
                                break;
                            }
                            _ => assert_eq!(pages, 0),
                        }
                    }
                    let [_, _, tracking] = requests(1, 1, 8);
                    write_frame(&mut tx, &rmp_serde::to_vec(&tracking)?).await
                };
                let (result, (), delivered) = tokio::join!(handler, authority, client);
                delivered?;
                assert!(result.unwrap_err().to_string().contains("roster binding"));
            }
            Ok::<_, anyhow::Error>(())
        })
        .await?
    }
}
