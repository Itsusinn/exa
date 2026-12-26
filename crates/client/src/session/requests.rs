//! Request state belongs to the current world. Only a successful enqueue enters
//! a waiting state. Request counters outlive panels so late replies cannot alias.
use super::*;

/// Independent streams on one transport. Only crafting starts over on succession.
#[derive(Default)]
pub(super) struct RequestIds {
    pub(super) needs: Sequence,
    pub(super) craft: Sequence,
    pub(super) unit: Sequence,
    pub(super) utility: Sequence,
    pub(super) assembly: Sequence,
    pub(super) distillation: Sequence,
    pub(super) pipe: Sequence,
}

#[derive(Default)]
pub(super) struct Sequence(u64);

impl Sequence {
    pub(super) fn last(&self) -> u64 {
        self.0
    }

    pub(super) fn observe(&mut self, watermark: u64) {
        self.0 = self.0.max(watermark);
    }

    pub(super) fn exhausted(&self) -> bool {
        self.next_after(0).is_none()
    }

    fn next_after(&self, watermark: u64) -> Option<u64> {
        self.0
            .max(watermark)
            .checked_add(1)
            .filter(|id| *id <= i64::MAX as u64)
    }

    pub(super) fn prepare<'a>(&'a mut self, wire: &'a dyn Transport) -> Option<Prepared<'a>> {
        self.prepare_after(wire, 0)
    }

    pub(super) fn prepare_after<'a>(
        &'a mut self,
        wire: &'a dyn Transport,
        watermark: u64,
    ) -> Option<Prepared<'a>> {
        Some(Prepared {
            id: self.next_after(watermark)?,
            sequence: self,
            wire,
        })
    }
}

/// Dropping a candidate (including on validation failure) leaves the stream untouched.
pub(super) struct Prepared<'a> {
    id: u64,
    sequence: &'a mut Sequence,
    wire: &'a dyn Transport,
}

impl Prepared<'_> {
    pub(super) fn id(&self) -> u64 {
        self.id
    }

    pub(super) fn send(self, message: ClientMessage) -> Result<u64, String> {
        self.wire.send(message)?;
        self.sequence.0 = self.id;
        Ok(self.id)
    }
}

#[derive(Default)]
pub(super) enum Assembly {
    #[default]
    Idle,
    Checking {
        master: u64,
        request_id: u64,
    },
    Report(AssemblyReport),
}

impl Assembly {
    pub(super) fn matches(&self, reply: &AssemblyReport) -> bool {
        let (master, request_id) = match self {
            Self::Idle => return false,
            Self::Checking { master, request_id } => (*master, *request_id),
            Self::Report(report) => (report.master_id, report.request_id),
        };
        master == reply.master_id && request_id == reply.request_id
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
