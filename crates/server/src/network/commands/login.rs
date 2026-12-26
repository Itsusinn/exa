//! Login publishes a fully registered connection in one reply. Initial messages
//! never compete with live snapshots or previews for queue capacity.
use super::{logout, Checkpoints, DesignService, Login, VoxelWorld, LIVE_CAPACITY};
use anyhow::Result;
use exa_protocol::{GameMode, ServerMessage};
use tokio::sync::{mpsc, oneshot};

pub(super) fn register(
    world: &mut VoxelWorld,
    designer: &mut DesignService,
    name: String,
    uuid: [u8; 16],
) -> Result<Login> {
    let id = world.allocate_player_id();
    let (tx, live) = mpsc::channel(LIVE_CAPACITY);
    let (far_tx, distant) = mpsc::channel(crate::voxel::distant::FAR_QUEUE_CAPACITY);
    // Validate embedded rows before creating a profile or design session.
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
}

pub(super) fn publish(
    world: &mut VoxelWorld,
    designer: &mut DesignService,
    saves: &mut Checkpoints,
    reply: oneshot::Sender<Result<Login>>,
    result: Result<Login>,
) {
    // The receiver can disappear after the mailbox check. Only an undelivered
    // success owns a registered session and needs a checkpoint.
    if let Err(Ok(login)) = reply.send(result) {
        logout(world, designer, saves, login.id);
    }
}
