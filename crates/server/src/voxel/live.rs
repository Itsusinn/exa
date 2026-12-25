//! One completed tick, under the authority's exclusive borrow. Only the
//! connection writer serializes these messages and checks the wire size.
use super::{
    delivery::Batch, Actor3d, GroundFrame, ServerMessage, Snapshot3d, VoxelWorld, TICKS_PER_SECOND,
};
use anyhow::{anyhow, Result};
use exa_protocol::frontier::world::WorldFrame;

#[cfg(test)]
mod tests;

impl VoxelWorld {
    pub(super) fn send_frames(&mut self, ids: &[u32], actors: &[Actor3d]) {
        let sync = self.clock.elapsed_ticks().is_multiple_of(TICKS_PER_SECOND);
        let mut slow = Vec::new();
        // Same sorted recipients as the input loop, including retired lives.
        // Do not dismount a failed viewer or change the shared scene mid-pass.
        for &id in ids {
            if let Err(error) = self.queue_frame(id, actors, sync) {
                slow.push((id, error));
            }
        }
        for (id, error) in slow {
            self.delivery_failed(id, error);
        }
    }

    fn live_snapshot(
        &self,
        id: u32,
        actors: &[Actor3d],
        inline: Vec<exa_protocol::GroundItem3d>,
    ) -> Snapshot3d {
        let p = &self.players[&id];
        Snapshot3d {
            survival: self.survival_view_for(id, p),
            /* Project the executed sequence from the verified FIFO.
             * Origin Rust: seq: p.last_seq,
             */
            seq: p.connection.inputs.snapshot_seq(),
            body: p.character.body,
            flying: p.actions.flying,
            actors: self.npcs.actors(p.character.body.position, actors),
            items: inline,
            hp: p.character.hp,
            inventory: p.character.inventory.clone(),
            log: self.player_log(p),
            container: p
                .actions
                .open_container
                .and_then(|pos| self.containers.get(&pos).cloned())
                .map(Box::new),
            container_error: p.actions.container_error.clone(),
        }
    }

    fn queue_frame(&mut self, id: u32, actors: &[Actor3d], sync: bool) -> Result<()> {
        let p = &self.players[&id];
        let tx = p.connection.tx.clone();
        let GroundFrame {
            pages,
            update,
            inline,
            next,
        } = self
            .ground_frame(id, p.view.ground_state)
            .map_err(|e| anyhow!("ground projection: {e:?}"))?;
        let snapshot = self.live_snapshot(id, actors, inline);
        let frontier = self.frontier_frame(id, &snapshot)?;
        let world = ServerMessage::World3d(Box::new(WorldFrame {
            snapshot,
            frontier,
            ground: update,
        }));
        let clock = sync.then(|| self.clock_sync());
        let count = usize::from(sync) + pages.len() + 1;
        // Atomic admission, not a transport transaction. A stalled peer gets
        // no prefix. A disconnect racing delivery discards the entire session.
        let batch = Batch::reserve(&tx, count)?;
        let messages = clock
            .into_iter()
            .chain(pages.into_iter().map(ServerMessage::GroundPage))
            .chain([world]);
        batch.send(messages)?;
        self.players
            .get_mut(&id)
            .expect("registered recipient")
            .view
            .ground_state = Some(next);
        Ok(())
    }
}
