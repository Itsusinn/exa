//! Correlate each pipe command with its reply. Only the authority accepts an anchor.
mod preview;
#[cfg(test)]
mod tests;

use super::*;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum PipeOperation {
    Begin,
    Lay,
    Cancel,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct PipeRequest {
    pub id: u64,
    pub operation: PipeOperation,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub(super) struct PipePlanKey {
    start: PipeAnchor,
    // A control edit can invalidate the accepted anchor without changing geometry.
    observed_start_revision: u64,
    end: PipeAnchor,
    terrain: u64,
    geometry: u64,
}

#[derive(Clone, Copy, Default, Debug, PartialEq, Eq)]
pub(super) enum Route {
    #[default]
    Off,
    Selecting,
    Starting(u64),
    Routing {
        id: u64,
        start: PipeAnchor,
    },
    Laying {
        id: u64,
        start: PipeAnchor,
    },
    Cancelling(u64),
}

impl Route {
    fn pending(self) -> Option<PipeRequest> {
        let (id, operation) = match self {
            Self::Starting(id) => (id, PipeOperation::Begin),
            Self::Laying { id, .. } => (id, PipeOperation::Lay),
            Self::Cancelling(id) => (id, PipeOperation::Cancel),
            Self::Off | Self::Selecting | Self::Routing { .. } => return None,
        };
        Some(PipeRequest { id, operation })
    }

    // The authority can revoke an acknowledged anchor even between clicks.
    fn receive(self, reply: &PipeRouteReply) -> Option<Self> {
        use PipeRouteStage::*;
        let id = reply.request_id;
        if !reply.valid() {
            return None;
        }
        if matches!(self, Self::Routing {id: current, ..} if current == id)
            && reply.stage == Cancelled
        {
            return Some(Self::Off);
        }
        if self.pending()?.id != id {
            return None;
        }
        match (self, reply.stage) {
            (_, Cancelled) | (Self::Cancelling(_), Rejected) => Some(Self::Off),
            (Self::Starting(_), Started | Rejected) | (Self::Laying { .. }, Rejected) => Some(
                reply
                    .anchor
                    .map_or(Self::Selecting, |start| Self::Routing { id, start }),
            ),
            (Self::Laying { .. }, Laid) => Some(Self::Selecting),
            _ => None,
        }
    }
}

impl Session {
    pub fn pipe_mode(&self) -> bool {
        !matches!(self.route, Route::Off | Route::Cancelling(_))
    }

    pub fn pipe_start(&self) -> Option<PipeAnchor> {
        match self.route {
            Route::Routing { start, .. } | Route::Laying { start, .. } => Some(start),
            _ => None,
        }
    }

    pub fn pipe_pending(&self) -> Option<u64> {
        self.pipe_request().map(|request| request.id)
    }

    pub fn pipe_request(&self) -> Option<PipeRequest> {
        self.route.pending()
    }

    pub(super) fn clear_pipe_route(&mut self) {
        self.route = Route::Off;
        self.pipe_target = None;
        self.discard_pipe_plan();
        self.pipe_status.clear();
    }

    pub(super) fn send_pipe(&mut self, make: impl FnOnce(u64) -> EquipmentCommand) -> bool {
        let generation = self.life_generation();
        let Some((wire, ids)) = self.connection.request_sender() else {
            return false;
        };
        let Some(request) = ids.pipe.prepare(wire) else {
            self.pipe_status = "铺管请求编号已用尽，请重连。".into();
            return false;
        };
        let id = request.id();
        let command = make(id);
        let next = match &command {
            EquipmentCommand::BeginPipe { .. } => Route::Starting(id),
            EquipmentCommand::LayPipe { start, .. } => Route::Laying { id, start: *start },
            EquipmentCommand::CancelPipe { .. } => Route::Cancelling(id),
            _ => return false,
        };
        match request.send(ClientMessage::Equipment(generation, command)) {
            Ok(_) => {
                self.route = next;
                true
            }
            Err(error) => {
                self.pipe_status = error;
                false
            }
        }
    }

    pub fn toggle_pipe_mode(&mut self) {
        if self.pipe_mode() {
            self.cancel_pipe_route();
            return;
        }
        if !self.model.ready
            || self.demo()
            || self.selected_equipment() != Some(EquipmentKind::Pipe)
        {
            self.pipe_status = "请先选择快捷栏中的管道。".into();
            return;
        }
        self.clear_pipe_route();
        self.route = Route::Selecting;
        self.pipe_status = "铺管：右键选择空闲接口；Esc / P 取消。".into();
    }

    pub fn cancel_pipe_route(&mut self) {
        if matches!(self.route, Route::Cancelling(_)) {
            return;
        }
        let active = self.pipe_mode();
        self.clear_pipe_route();
        if active && self.model.ready {
            // A newer cancellation supersedes a queued begin/lay response. Never
            // retry a timed-out lay automatically: the authority may have committed it.
            self.send_pipe(|request_id| EquipmentCommand::CancelPipe { request_id });
        }
    }

    pub(super) fn accept_pipe_reply(&mut self, reply: PipeRouteReply) {
        let Some(next) = self.route.receive(&reply) else {
            return;
        };
        if reply.stage == PipeRouteStage::Started {
            self.pipe_plan_key = None;
        } else {
            self.clear_pipe_route();
        }
        self.route = next;
        self.pipe_status = reply.message;
    }

    pub fn click_pipe_route(&mut self, yaw: f32, pitch: f32) {
        self.update_pipe_route(yaw, pitch);
        // Revalidation may itself cancel the tool. Never send Begin after Cancel.
        match self.route {
            Route::Routing { start, .. } => {
                let Some(end) = self.pipe_target else {
                    return;
                };
                if self.pipe_plan.is_empty() {
                    return;
                }
                let cells = self.pipe_plan.iter().map(|(cell, _)| *cell).collect();
                let inventory_revision = self.model.inventory.revision;
                if self.send_pipe(|request_id| EquipmentCommand::LayPipe {
                    request_id,
                    start,
                    end,
                    cells,
                    yaw,
                    pitch,
                    inventory_revision,
                }) {
                    self.pipe_status = "等待服务端确认整条管路… Esc / P 取消草稿。".into();
                }
            }
            Route::Selecting => {
                let sent = self.send_pipe(|request_id| EquipmentCommand::BeginPipe {
                    request_id,
                    yaw,
                    pitch,
                });
                if sent {
                    self.pipe_status = "等待服务端确认起点… Esc / P 取消。".into();
                }
            }
            _ => {}
        }
    }
}
