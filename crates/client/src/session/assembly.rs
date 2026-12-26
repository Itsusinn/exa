//! An inspection belongs to both its master device and the latest enqueued check.
use super::*;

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
    fn matches(&self, reply: &AssemblyReport) -> bool {
        let (master, request_id) = match self {
            Self::Idle => return false,
            Self::Checking { master, request_id } => (*master, *request_id),
            // Only a subsequent invalidation may replace the displayed report.
            Self::Report(report)
                if reply.status == AssemblyStatus::Stale
                    && report.status != AssemblyStatus::Stale =>
            {
                (report.master_id, report.request_id)
            }
            Self::Report(_) => return false,
        };
        master == reply.master_id && request_id == reply.request_id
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

    pub fn clear_assembly(&mut self) {
        self.assembly = Assembly::Idle;
        self.model.assembly_reply = None;
    }

    pub(super) fn accept_assembly_reply(&mut self, reply: AssemblyReport) {
        if self.assembly.matches(&reply) && reply.valid() {
            self.assembly = Assembly::Report(reply);
        }
    }

    pub fn check_assembly(&mut self, id: u64, revision: u64, yaw: f32, pitch: f32) {
        if !self.model.ready || self.demo() {
            return;
        }
        let generation = self.life_generation();
        let Some((wire, ids)) = self.connection.request_sender() else {
            return;
        };
        let Some(request) = ids.assembly.prepare(wire) else {
            self.model.container_error = "结构检查请求编号已用尽，请重连。".into();
            return;
        };
        let request_id = request.id();
        match request.send(ClientMessage::Equipment(
            generation,
            EquipmentCommand::CheckAssembly {
                request_id,
                id,
                revision,
                yaw,
                pitch,
            },
        )) {
            Ok(request_id) => {
                self.assembly = Assembly::Checking {
                    master: id,
                    request_id,
                };
            }
            Err(error) => self.model.container_error = error,
        }
    }
}
