//! A connection remembers one reply. Replays and stale commands never replace it.
use super::Slot;
use exa_protocol::{DistillationReply, DistillationResult, DistillationSpec, DistillationStatus};

#[derive(Default)]
pub(super) struct Session {
    pub(super) latest: Option<DistillationReply>,
}

impl Session {
    fn remember(&mut self, answer: DistillationReply) -> DistillationReply {
        self.latest = Some(answer.clone());
        answer
    }

    pub(super) fn calculate(
        &mut self,
        slot: &mut Slot,
        player: u32,
        request: u64,
        spec: DistillationSpec,
    ) -> DistillationReply {
        if let Some(last) = &self.latest {
            if request == last.request_id {
                return last.clone();
            }
            if request < last.request_id {
                return reply(request, DistillationStatus::Rejected, "设计请求已过期。");
            }
        }
        // Even an invalid replacement supersedes this player's pending result.
        slot.cancel_for(player, None);
        let answer = if !spec.valid() {
            reply(
                request,
                DistillationStatus::Rejected,
                "参数超出二元蒸馏设计器范围。",
            )
        } else if slot.try_start(player, request, spec) {
            reply(
                request,
                DistillationStatus::Running,
                "正在计算稳态二元蒸馏设计…",
            )
        } else {
            reply(
                request,
                DistillationStatus::Rejected,
                "设计计算器忙，请稍后重新计算。",
            )
        };
        self.remember(answer)
    }

    pub(super) fn cancel(
        &mut self,
        slot: &mut Slot,
        player: u32,
        request: u64,
    ) -> DistillationReply {
        let Some(last) = self
            .latest
            .as_ref()
            .filter(|last| last.request_id == request)
        else {
            return reply(
                request,
                DistillationStatus::Rejected,
                "取消请求已过期或不存在。",
            );
        };
        if last.status != DistillationStatus::Running {
            return last.clone();
        }
        slot.cancel_for(player, Some(request));
        self.remember(reply(
            request,
            DistillationStatus::Cancelled,
            "计算已取消。",
        ))
    }

    pub(super) fn complete(
        &mut self,
        request: u64,
        result: Result<DistillationResult, String>,
    ) -> DistillationReply {
        let answer = match result {
            Ok(result) if result.valid() => DistillationReply {
                request_id: request,
                status: DistillationStatus::Completed,
                message: "计算完成，组分、能量与相平衡校验通过。".into(),
                result: Some(result),
            },
            Ok(_) => reply(
                request,
                DistillationStatus::Failed,
                "计算结果超出允许范围，未发布。",
            ),
            Err(error) => reply(request, DistillationStatus::Failed, &error),
        };
        self.remember(answer)
    }
}

pub(super) fn reply(
    request_id: u64,
    status: DistillationStatus,
    message: &str,
) -> DistillationReply {
    let mut message = message.to_owned();
    while message.len() > 512 {
        message.pop();
    }
    DistillationReply {
        request_id,
        status,
        message,
        result: None,
    }
}
