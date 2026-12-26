//! Two-click pipe construction. Only a fresh request can publish a new result.
mod anchors;
mod plan;
#[cfg(test)]
mod tests;
pub(super) mod transaction;

use super::*;
use transaction::Request;

impl VoxelWorld {
    pub(super) fn pipe_command(&mut self, player: u32, command: EquipmentCommand) {
        // A denied construction attempt must not cancel anyone's anchor.
        if matches!(command, EquipmentCommand::CancelPipe { .. })
            || !self.is_seated_survivor(player)
        {
            self.expire_pipe_starts();
        }
        let request_id = match command {
            EquipmentCommand::BeginPipe { request_id, .. }
            | EquipmentCommand::LayPipe { request_id, .. }
            | EquipmentCommand::CancelPipe { request_id } => request_id,
            _ => return,
        };

        // Expiry may already have disconnected the requester.
        let Some(p) = self.players.get(&player) else {
            return;
        };
        let last = p.connection.pipe_reply.as_ref().map(|r| (r.request_id, r));
        let delivery = match transaction::request(request_id, last, &command) {
            Request::Invalid => {
                let p = self.players.get_mut(&player).unwrap();
                p.actions.container_error = "无效铺管请求编号。".into();
                return;
            }
            Request::Cached(last) => p.queue_pipe_reply(last.clone()),
            Request::Old => p.queue_pipe_reply(PipeRouteReply {
                request_id,
                stage: PipeRouteStage::Rejected,
                anchor: p.connection.pipe_start(),
                message: "铺管请求已过期。".into(),
            }),
            Request::New(command) => {
                let plan = self.plan_pipe(player, p, command);
                let p = self.players.get_mut(&player).unwrap();
                let result = plan.and_then(|plan| {
                    plan.commit(&mut self.industry, &mut self.terrain, p, self.tick)
                });
                let reply = p.record_pipe_result(request_id, result);
                p.queue_pipe_reply(reply)
            }
        };
        if let Err(error) = delivery {
            self.delivery_failed(player, error);
        }
    }

    pub(super) fn cancel_pipe_start(&mut self, player: u32, message: &str) {
        let Some(p) = self.players.get_mut(&player) else {
            return;
        };
        let Some(last) = p
            .connection
            .pipe_reply
            .as_mut()
            .filter(|r| r.anchor.is_some())
        else {
            return;
        };
        last.stage = PipeRouteStage::Cancelled;
        last.anchor = None;
        last.message = message.into();
        let reply = last.clone();
        if let Err(error) = p.queue_pipe_reply(reply) {
            self.delivery_failed(player, error);
        }
    }
}

impl Player {
    fn record_pipe_result(
        &mut self,
        request_id: u64,
        result: Result<(PipeRouteStage, Option<PipeAnchor>)>,
    ) -> PipeRouteReply {
        let (stage, anchor, mut message) = match result {
            Ok((stage, anchor)) => (stage, anchor, String::new()),
            Err(e) => (
                PipeRouteStage::Rejected,
                self.connection.pipe_start(),
                e.to_string(),
            ),
        };
        while message.len() > 256 {
            message.pop();
        }
        let reply = PipeRouteReply {
            request_id,
            stage,
            anchor,
            message,
        };
        self.actions.container_error = reply.message.clone();
        self.connection.pipe_reply = Some(reply.clone());
        reply
    }

    fn queue_pipe_reply(&self, reply: PipeRouteReply) -> Result<()> {
        self.connection
            .queue_required(ServerMessage::PipeRouteReply(reply))
    }
}
