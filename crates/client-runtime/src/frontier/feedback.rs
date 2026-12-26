use super::{Feedback, Frame, FrontierEvents, Status};

fn receipt(id: u64, success: bool, message: String) -> Status {
    if success {
        Status::Completed(id, message)
    } else {
        Status::Rejected(id, message)
    }
}

impl Feedback {
    pub(super) fn receive(&mut self, unread: &mut FrontierEvents, events: FrontierEvents) {
        if let Some((request, reply, effect)) = events.vehicle {
            let mut text = reply.message.clone();
            if let Some(id) = reply.id {
                text += &format!("  车 #{id}");
                if let Some(revision) = reply.revision {
                    text += &format!(" v{revision}");
                }
            }
            self.vehicle = receipt(reply.request_id, reply.success, text);
            unread.vehicle.get_or_insert((request, reply, effect));
        }
        if let Some((request, reply)) = events.resident {
            self.resident = receipt(reply.request_id, reply.success, reply.message.clone());
            unread.resident.get_or_insert((request, reply));
        }
        if let Some(page) = events.page {
            self.page = Status::Completed(page.request_id, "追踪已更新".into());
            unread.page.get_or_insert(page);
        }
    }

    pub(super) fn pending(&mut self, frame: &Frame<'_>) {
        let Some(online) = frame.world.online() else {
            return;
        };
        if let Some(r) = online.transfer().and_then(|t| t.pending()) {
            self.vehicle = Status::Waiting(r.request_id);
        }
        if let Some(d) = online.dialogue() {
            if let Some(r) = d.pending_resident() {
                self.resident = Status::Waiting(r.request_id);
            }
            if let Some(r) = d.pending_page() {
                self.page = Status::Waiting(r.request_id);
            }
        }
    }
}
