//! QUIC tasks own only this bounded mailbox and their streams. Every connection
//! waits for its last command's outcome before submitting the next one.
use super::{checkpoint::Checkpoints, distillation::DesignService, VoxelWorld};
use anyhow::{Context, Result};
use exa_protocol::{ClientMessage, GameMode, ServerMessage};
use quinn::Connection;
use std::sync::Arc;
use tokio::sync::{mpsc, oneshot, Mutex};

const CAPACITY: usize = 64;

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
    pub id: u32,
    pub initial: Vec<ServerMessage>,
    pub live: mpsc::Receiver<ServerMessage>,
    pub distant: mpsc::Receiver<ServerMessage>,
}

pub(super) enum Command {
    Login {
        name: String,
        uuid: [u8; 16],
        connection: Connection,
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

    pub(super) async fn login(
        &self,
        name: String,
        uuid: [u8; 16],
        connection: Connection,
    ) -> Result<Login> {
        self.request(|reply| Command::Login {
            name,
            uuid,
            connection,
            reply,
        })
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
            Self::Login {
                name,
                uuid,
                connection,
                reply,
            } => {
                if reply.is_closed() {
                    return;
                }
                let id = world.allocate_player_id();
                let (tx, live) = mpsc::channel(64);
                let (far_tx, distant) = mpsc::channel(crate::voxel::distant::FAR_QUEUE_CAPACITY);
                let result = (|| {
                    // Validate the embedded rows before registering any player. Keep
                    // login traffic out of the bounded live and distant queues.
                    let recipes = (world.mode() == GameMode::Survival)
                        .then(crate::recipes::practice_table)
                        .transpose()?;
                    let rotation = world.register_profile(id, uuid, name, tx.clone())?;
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
                    designer.register(id, tx, connection);
                    Ok(Login {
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
        ClientMessage::Distillation(command) => designer.command(id, command),
        ClientMessage::Logout => {
            designer.unregister(id);
            world.unregister_player(id);
            saves.request();
        }
        ClientMessage::Login { .. } | ClientMessage::Ping { .. } => {}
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
}
