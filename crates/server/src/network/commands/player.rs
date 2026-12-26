//! Admission uses the authenticated connection ID. A request carrying its own
//! identity and replay counter still has to pass the corresponding world checks.
use super::{logout, Checkpoints, DesignService, VoxelWorld};
use anyhow::Result;
use exa_protocol::{ClientMessage, ServerMessage};

fn admitted(world: &VoxelWorld, id: u32, message: &ClientMessage) -> bool {
    match message {
        // Even discarded input must consume its ordered stream sequence.
        ClientMessage::Input3d { .. }
        | ClientMessage::NewCharacter { .. }
        | ClientMessage::Ping { .. }
        | ClientMessage::Logout => true,
        ClientMessage::Login { .. } => false,

        ClientMessage::Inventory(generation, _)
        | ClientMessage::Container(generation, _)
        | ClientMessage::Equipment(generation, _)
        | ClientMessage::EditBlock(generation, _) => world.matches_life(id, *generation),

        ClientMessage::Vehicle(_)
        | ClientMessage::Community(_)
        | ClientMessage::Tracking(_)
        | ClientMessage::Needs(_)
        | ClientMessage::Craft(_)
        | ClientMessage::Chat3d { .. }
        | ClientMessage::Distillation(_) => !world.awaiting_successor(id),
    }
}

pub(super) fn apply_player(
    world: &mut VoxelWorld,
    designer: &mut DesignService,
    saves: &mut Checkpoints,
    id: u32,
    message: ClientMessage,
) -> Result<()> {
    if !admitted(world, id, &message) {
        return Ok(());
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
        ClientMessage::Logout => logout(world, designer, saves, id),
        ClientMessage::Ping { seq } => world.send_required(id, ServerMessage::Pong { seq }),
        ClientMessage::Login { .. } => {}
    }
    Ok(())
}
