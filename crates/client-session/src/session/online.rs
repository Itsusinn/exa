//! The active transport owns the ordered welcome boundary. Never derive a
//! click's provenance from the latest displayed model at submission time.
use super::*;
pub use exa_client_state::{
    frontier::dialogue::{Interaction, PageTurn},
    voxel::{
        online::{SubmitError, VehicleClick},
        transfer::Effect as VehicleEffect,
    },
};
use exa_protocol::{
    community::{Receipt, Request},
    frontier::private::PageRequest,
    vehicle::{VehicleRequest, VehicleResult},
};

#[cfg(test)]
mod tests;

/// Latest unread completion per independent single-outstanding stream.
/// A tick cannot accept new clicks while draining the FIFO, so later
/// unchanged frames in that batch cannot hide a terminal result.
#[derive(Default, Debug, PartialEq)]
pub struct FrontierEvents {
    pub vehicle: Option<(VehicleRequest, VehicleResult, VehicleEffect)>,
    pub resident: Option<(Request, Receipt)>,
    pub page: Option<PageRequest>,
}

impl Session {
    pub fn take_frontier_events(&mut self) -> FrontierEvents {
        std::mem::take(&mut self.frontier_events)
    }

    /// Capture together with the displayed owner and exact target or page.
    pub fn frontier_source(&self) -> Option<u64> {
        let source = self.connection.source()?;
        let state = self.model.online()?;
        (state.source().connection == source && !state.failed()).then_some(source)
    }

    pub(crate) fn input_paused(&self) -> bool {
        self.model.online().is_some_and(|s| !s.allows_input())
    }

    fn check_source(&self, source: u64) -> Result<(), SubmitError> {
        match self.frontier_source() {
            None => Err(SubmitError::Unavailable),
            Some(current) if current != source => Err(SubmitError::Stale),
            Some(_) => Ok(()),
        }
    }

    pub fn request_vehicle(
        &mut self,
        source: u64,
        click: VehicleClick,
    ) -> Result<VehicleRequest, SubmitError> {
        self.check_source(source)?;
        let wire = self
            .connection
            .transport()
            .ok_or(SubmitError::Unavailable)?;
        self.model
            .request_vehicle(source, click, |r| wire.send(ClientMessage::Vehicle(r)))
    }

    pub fn request_resident(
        &mut self,
        source: u64,
        click: Interaction,
    ) -> Result<Request, SubmitError> {
        self.check_source(source)?;
        let wire = self
            .connection
            .transport()
            .ok_or(SubmitError::Unavailable)?;
        self.model
            .request_resident(source, click, |r| wire.send(ClientMessage::Community(r)))
    }

    pub fn request_page(
        &mut self,
        source: u64,
        turn: PageTurn,
    ) -> Result<PageRequest, SubmitError> {
        self.check_source(source)?;
        let wire = self
            .connection
            .transport()
            .ok_or(SubmitError::Unavailable)?;
        self.model
            .request_page(source, turn, |r| wire.send(ClientMessage::Tracking(r)))
    }

    pub(super) fn receive_message(
        &mut self,
        source: u64,
        message: ServerMessage,
    ) -> Result<(), String> {
        if let ServerMessage::Welcome3d {
            player_id,
            rotation,
            ..
        } = message
        {
            self.model
                .begin_online(source, player_id, rotation)
                .map_err(|error| format!("登录失败（连接 {source}）{error:?}"))?;
            self.reset_world();
            self.status = "正在加载世界…".into();
            return Ok(());
        }

        if let ServerMessage::Pong { seq } = message {
            self.observe_container_marker(seq);
        }
        let recipes = matches!(message, ServerMessage::RecipeCatalog(_));
        let previous = self.life_generation();
        let pending = self
            .model
            .online()
            .and_then(|s| s.transfer())
            .and_then(|t| t.pending())
            .copied();
        let Some(effects) = self
            .model
            .receive_online(source, message)
            .map_err(|error| format!("同步失败（连接 {source}）{error:?}"))?
        else {
            // A malformed table is retained as a diagnostic by the offline
            // catalog API. Do not carry that invalid login into online play.
            if recipes {
                self.model
                    .recipe_table()
                    .map_err(|why| format!("Login（连接 {source}）{why}"))?;
            }
            return Ok(());
        };
        self.publish_container();
        if effects.reset_interpolation {
            self.motion_revision = self.motion_revision.wrapping_add(1);
        }
        if effects.life_changed {
            self.frontier_events = FrontierEvents::default();
            if previous != 0 {
                self.clear_pipe_route();
                self.clear_assembly();
                self.close_distillation();
                self.column_design = None;
            }
        }
        self.observe_crafting(previous);
        self.observe_utility(previous);
        if !matches!(
            effects.vehicle,
            VehicleEffect::Unchanged | VehicleEffect::Waiting
        ) {
            let result = self
                .model
                .online()
                .and_then(|s| s.private())
                .and_then(|p| p.vehicle_result.as_ref());
            let (request, result) = pending.zip(result).ok_or("缺失车辆请求或终态回执")?;
            self.frontier_events.vehicle = Some((request, result.clone(), effects.vehicle));
        }
        if let Some(done) = effects.dialogue.resident {
            self.frontier_events.resident = Some(done);
        }
        if let Some(page) = effects.dialogue.page {
            self.frontier_events.page = Some(page);
        }
        // A later unchanged frame must not erase the last change marker.
        // Consumers compare Online::ground_changed_at() within this source.
        Ok(())
    }
}
