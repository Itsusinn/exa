//! Request state belongs to the current world. Only a successful enqueue enters
//! a waiting state. Request counters outlive panels so late replies cannot alias.
use super::*;

#[derive(Default)]
pub(super) enum Assembly {
    #[default]
    Idle,
    Checking {
        master: u64,
    },
    Report(AssemblyReport),
}

impl Assembly {
    pub(super) fn master(&self) -> Option<u64> {
        match self {
            Self::Idle => None,
            Self::Checking { master } => Some(*master),
            Self::Report(report) => Some(report.master_id),
        }
    }
}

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

    pub(super) fn receive(&mut self, reply: DistillationReply) -> bool {
        let Self::Computing { id, spec, progress } = self else {
            return false;
        };
        if reply.request_id != *id || !reply.valid() {
            return false;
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
    pub(super) fn pending(self) -> Option<u64> {
        match self {
            Self::Starting(id) | Self::Laying { id, .. } | Self::Cancelling(id) => Some(id),
            _ => None,
        }
    }

    // The authority can revoke an acknowledged anchor even between clicks.
    pub(super) fn receive(self, reply: &PipeRouteReply) -> Option<Self> {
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
        if self.pending() != Some(id) {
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
    pub fn assembly_pending(&self) -> bool {
        matches!(self.assembly, Assembly::Checking { .. })
    }
    pub fn assembly_report(&self) -> Option<&AssemblyReport> {
        match &self.assembly {
            Assembly::Report(report) => Some(report),
            _ => None,
        }
    }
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
        self.route.pending()
    }
}
