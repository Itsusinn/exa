use exa_protocol::{
    DistillationReply, DistillationResult, DistillationSpec, DistillationStatus as Status,
};

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Phase {
    Ready,
    Queued,
    Running,
    Cancelled,
    /// 旧任务已在本地作废，等待 Session 将取消请求送入队列。
    WaitingForCancel,
    Rejected,
    Failed,
    Completed,
}

#[derive(Debug)]
pub struct Report<'a> {
    pub phase: Phase,
    /// 只在收到回执后可知，排队时不猜测请求号。
    pub request_id: Option<u64>,
    pub message: &'a str,
    /// 发送失败时保留上次已提交的回执，另行显示本地提示。
    pub local: &'a str,
    pub result: Option<&'a DistillationResult>,
    pub outdated: bool,
}

impl<'a> Report<'a> {
    pub fn pending(&self) -> bool {
        matches!(self.phase, Phase::Queued | Phase::Running)
    }

    /// 保留原诊断，界面可在它之前显示中文说明。
    pub fn explanation(&self) -> Option<&'static str> {
        if self.phase != Phase::Failed {
            return None;
        }
        let reason = self.message;
        let explanation = if ["bubble", "temperature", "equilibrium phases"]
            .iter()
            .any(|term| reason.contains(term))
        {
            "在 293.15–400 K 内未找到有效气液平衡，请调整压力或组成。"
        } else if reason.contains("time budget") {
            "计算达到时间上限，请减少理想板数或调整参数。"
        } else if reason.contains("audit") {
            "计算未通过独立守恒或相平衡复核，未发布结果。"
        } else {
            "未得到有效设计，请检查参数和诊断后重试。"
        };
        Some(explanation)
    }

    pub(super) fn observe(
        draft: &DistillationSpec,
        submitted: Option<&DistillationSpec>,
        pending: bool,
        cancel_pending: bool,
        reply: Option<&'a DistillationReply>,
        local: &'a str,
    ) -> Self {
        let mut report = Self {
            phase: Phase::Ready,
            request_id: None,
            message: "",
            local,
            result: None,
            outdated: false,
        };
        let Some(reply) = reply else {
            report.phase = if cancel_pending {
                Phase::WaitingForCancel
            } else if pending {
                Phase::Queued
            } else if submitted.is_some() {
                Phase::Cancelled
            } else {
                Phase::Ready
            };
            return report;
        };

        // Session 已按当前请求号过滤。还须确认报告确属当时的输入，不能与
        // 正在编辑的草稿比较后直接丢弃，也不能展示不匹配的级数据。
        report.request_id = Some(reply.request_id);
        if submitted.is_none()
            || !reply.valid()
            || pending != (reply.status == Status::Running)
            || reply
                .result
                .as_ref()
                .is_some_and(|r| Some(&r.spec) != submitted)
        {
            report.phase = Phase::Failed;
            report.message = "计算回执与提交参数或任务状态不符，未发布结果。";
            return report;
        }
        report.message = &reply.message;
        report.phase = match reply.status {
            Status::Running => Phase::Running,
            Status::Cancelled => Phase::Cancelled,
            Status::Rejected => Phase::Rejected,
            Status::Failed => Phase::Failed,
            Status::Completed => Phase::Completed,
        };
        report.result = reply.result.as_ref();
        report.outdated = report.result.is_some_and(|r| &r.spec != draft);
        report
    }
}
