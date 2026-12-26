//! The panel owns the displayed job. Cancellation may outlive a closed panel.
use super::*;

#[cfg(test)]
mod tests;

#[derive(Default)]
pub(super) enum Design {
    #[default]
    Closed,
    Idle {
        last: Option<DistillationSpec>,
    },
    Computing {
        id: u64,
        spec: DistillationSpec,
        progress: Option<DistillationReply>,
    },
    Finished {
        spec: DistillationSpec,
        reply: DistillationReply,
    },
}

impl Design {
    pub(super) fn active(&self) -> Option<u64> {
        match self {
            Self::Computing { id, .. } => Some(*id),
            _ => None,
        }
    }

    fn receive(&mut self, mut reply: DistillationReply) -> bool {
        let Self::Computing { id, spec, progress } = self else {
            return false;
        };
        if reply.request_id != *id {
            return false;
        }
        // Client3d already filters malformed messages. Treat a mismatched completion as
        // terminal so it cannot expose a different design or leave the tool waiting.
        if !reply.valid_for(spec) {
            reply = DistillationReply {
                request_id: *id,
                status: DistillationStatus::Failed,
                message: Session::INVALID_DISTILLATION_REPLY.into(),
                result: None,
            };
        }
        if reply.status == DistillationStatus::Running {
            *progress = Some(reply);
        } else {
            *self = Self::Finished {
                spec: spec.clone(),
                reply,
            };
        }
        true
    }
}

impl Session {
    pub const INVALID_DISTILLATION_REPLY: &'static str =
        "计算回执与提交参数或任务状态不符，未发布结果。";

    pub fn distillation_open(&self) -> bool {
        !matches!(self.design, Design::Closed)
    }

    pub fn distillation_pending(&self) -> bool {
        self.design.active().is_some()
    }

    pub fn distillation_cancel_pending(&self) -> bool {
        self.distillation_cancel_pending.is_some()
    }

    pub fn distillation_spec(&self) -> Option<&DistillationSpec> {
        match &self.design {
            Design::Closed => None,
            Design::Idle { last } => last.as_ref(),
            Design::Computing { spec, .. } | Design::Finished { spec, .. } => Some(spec),
        }
    }

    pub fn distillation_reply(&self) -> Option<&DistillationReply> {
        match &self.design {
            Design::Computing { progress, .. } => progress.as_ref(),
            Design::Finished { reply, .. } => Some(reply),
            _ => None,
        }
    }

    pub fn open_distillation(&mut self) -> bool {
        if !self.model.ready || self.demo() || self.model.hp <= 0 {
            return false;
        }
        if !self.distillation_open() {
            self.design = Design::Idle { last: None };
        }
        true
    }

    // Replacing the world discards every job, including an unsent cancellation.
    pub(super) fn reset_distillation(&mut self) {
        self.clear_distillation();
        self.distillation_cancel_pending = None;
    }

    fn clear_distillation(&mut self) {
        self.design = Design::Closed;
        self.distillation_message.clear();
        self.model.distillation_reply = None;
    }

    pub fn close_distillation(&mut self) {
        self.cancel_distillation();
        self.clear_distillation();
    }

    pub(super) fn flush_distillation_cancel(&mut self) {
        if let (Some(request_id), Some(transport)) = (
            self.distillation_cancel_pending,
            self.connection.transport(),
        ) {
            if transport
                .send(ClientMessage::Distillation(DistillationCommand::Cancel {
                    request_id,
                }))
                .is_ok()
            {
                self.distillation_cancel_pending = None;
            }
        }
    }

    pub fn cancel_distillation(&mut self) {
        if let Some(id) = self.design.active() {
            self.distillation_cancel_pending = Some(id);
        }
        if self.distillation_open() {
            self.design = Design::Idle {
                last: self.distillation_spec().cloned(),
            };
        }
        self.distillation_message = "已取消请求。".into();
        self.flush_distillation_cancel();
    }

    pub fn calculate_distillation(&mut self, spec: DistillationSpec) -> bool {
        if !self.distillation_open() || !self.model.ready || self.demo() || self.model.hp <= 0 {
            return false;
        }
        self.flush_distillation_cancel();
        if self.distillation_cancel_pending() {
            self.distillation_message = "等待取消请求进入发送队列，请稍后重试。".into();
            return false;
        }
        if !spec.valid() {
            self.distillation_message = "参数超出计算器支持范围，请检查输入。".into();
            return false;
        }
        if self.distillation_pending() {
            self.distillation_message = "请等待当前计算，或先取消。".into();
            return false;
        }
        let Some((wire, ids)) = self.connection.request_sender() else {
            return false;
        };
        let Some(request) = ids.distillation.prepare(wire) else {
            self.distillation_message = "计算请求编号已用尽，请重连。".into();
            return false;
        };
        let request_id = request.id();
        match request.send(ClientMessage::Distillation(
            DistillationCommand::Calculate {
                request_id,
                spec: spec.clone(),
            },
        )) {
            Ok(request_id) => {
                self.design = Design::Computing {
                    id: request_id,
                    spec,
                    progress: None,
                };
                self.distillation_message.clear();
                true
            }
            Err(error) => {
                self.distillation_message = error;
                false
            }
        }
    }

    pub(super) fn accept_distillation_reply(&mut self, reply: DistillationReply) {
        if self.design.receive(reply) {
            self.distillation_message.clear();
        }
    }
}
