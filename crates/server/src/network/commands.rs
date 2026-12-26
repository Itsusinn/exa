//! QUIC tasks own only this bounded mailbox and their streams. Every connection
//! waits for its last command's outcome before submitting the next one.
use super::{checkpoint::Checkpoints, distillation::DesignService, VoxelWorld};
use anyhow::{Context, Result};
use exa_protocol::{ClientMessage, ServerMessage};
use std::sync::Arc;
use tokio::sync::{mpsc, oneshot, Mutex};

mod login;
mod player;
use player::apply_player;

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
                let result = login::register(world, designer, name, uuid);
                login::publish(world, designer, saves, reply, result);
            }
            Self::Player { id, message, reply } => {
                // Once queued, player commands (including logout) run in order
                // even if the connection stops waiting for their result.
                let result = apply_player(world, designer, saves, id, message);
                let _ = reply.send(result);
            }
        }
    }
}

// A failed live delivery may already have removed the player. Always revoke
// design work and request a save, including on late or repeated logout.
fn logout(world: &mut VoxelWorld, designer: &mut DesignService, saves: &mut Checkpoints, id: u32) {
    designer.unregister(id);
    world.unregister_player(id);
    saves.request();
}

#[cfg(test)]
mod tests;
