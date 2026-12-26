//! Session owns pipe routing. Retain only the latest handoff so planning hints cannot overwrite receipts.
use super::{CommandError, Host, Session, View};
use crate::input::{Context, Input};
use exa_client_session::presentation::equipment_ports;
use exa_protocol::{PipeAnchor, PIPE_ITEM};
use std::borrow::Cow;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Operation {
    Begin,
    Lay,
    Cancel,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Request {
    pub id: u64,
    pub operation: Operation,
}

impl Request {
    pub(in crate::host) fn pending(s: &Session) -> Option<Self> {
        Some(Self {
            id: s.pipe_pending()?,
            operation: if !s.pipe_mode() {
                Operation::Cancel
            } else if s.pipe_start().is_some() {
                Operation::Lay
            } else {
                Operation::Begin
            },
        })
    }
}

/// Session consumed the raw response. Record the retained start and server message at completion.
/// Never infer Laid or Rejected from text or treat cancellation as rollback of a committed transaction.
#[derive(Debug)]
pub struct Receipt {
    pub request: Request,
    pub retained: Option<PipeAnchor>,
    pub active: bool,
    pub message: String,
}

#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Anchor {
    pub key: PipeAnchor,
    pub position: [f32; 3],
    pub normal: [i32; 3],
}

fn anchor(s: &Session, key: PipeAnchor) -> Option<Anchor> {
    let device = s.model.terrain.equipment.get(&key.id)?;
    if key.revision != device.revision {
        return None;
    }
    let port = equipment_ports(device)
        .into_iter()
        .find(|p| p.id == key.port)?;
    Some(Anchor {
        key,
        position: port.position,
        normal: port.normal,
    })
}

#[derive(Debug)]
pub struct Route<'a> {
    pub active: bool,
    pub pending: Option<Request>,
    pub receipt: Option<&'a Receipt>,
    pub revision: u64,
    pub start: Option<Anchor>,
    pub target: Option<Anchor>,
    /// One new segment per cell. Number both connectors in -X, +X, -Y, +Y, -Z, +Z order.
    pub cells: &'a [([i32; 3], [u8; 2])],
    pub elbows: usize,
    pub held: u32,
    pub message: Cow<'a, str>,
}

impl Route<'_> {
    pub fn materials(&self) -> usize {
        self.cells.len()
    }

    pub fn can_submit(&self) -> bool {
        self.active
            && self.pending.is_none()
            && self.start.is_some()
            && self.target.is_some()
            && !self.cells.is_empty()
            && self.held as usize >= self.materials()
    }
}

#[derive(Default)]
pub(in crate::host) struct State {
    selection: Option<u8>,
    route_slot: Option<u8>,
    receipt: Option<Receipt>,
}

impl State {
    pub(super) fn queued_slot(&mut self, slot: u8) {
        self.selection = Some(slot);
    }

    pub(in crate::host) fn selection_ready(&self, s: &Session) -> bool {
        self.selection
            .is_none_or(|slot| slot == s.model.inventory.selected)
    }

    pub(super) fn toggle(&mut self, s: &mut Session) {
        self.receipt = None;
        s.toggle_pipe_mode();
        self.route_slot = s.pipe_mode().then_some(s.model.inventory.selected);
    }

    pub(in crate::host) fn cancel(&mut self, s: &mut Session) {
        self.route_slot = None;
        if s.pipe_mode() {
            s.cancel_pipe_route();
            self.receipt = None;
        }
    }

    pub(in crate::host) fn refresh(&mut self, s: &Session, pending: Option<Request>) {
        if self.selection_ready(s) {
            self.selection = None;
        }
        // The authority may revoke a confirmed start between clicks.
        let completed = pending.or_else(|| {
            self.receipt
                .as_ref()
                .filter(|r| r.retained.is_some() && !s.pipe_mode())
                .map(|r| r.request)
        });
        if let Some(request) = completed.filter(|_| s.pipe_pending().is_none()) {
            self.receipt = Some(Receipt {
                request,
                retained: s.pipe_start(),
                active: s.pipe_mode(),
                message: s.pipe_status.clone(),
            });
        }
    }

    pub(super) fn route<'a>(&'a self, s: &'a Session) -> Route<'a> {
        let held: u32 = s
            .model
            .inventory
            .slots
            .iter()
            .flatten()
            .filter(|item| item.item_id == PIPE_ITEM)
            .map(|item| item.quantity)
            .sum();
        let cells = &s.pipe_plan;
        let message = if s.pipe_pending().is_none() && cells.len() > held as usize {
            Cow::Owned(format!(
                "管道不足，需要 {} 件，背包有 {held} 件",
                cells.len()
            ))
        } else {
            Cow::Borrowed(s.pipe_status.as_str())
        };
        Route {
            active: s.pipe_mode(),
            pending: Request::pending(s),
            receipt: self.receipt.as_ref(),
            revision: s.pipe_plan_revision,
            start: s.pipe_start().and_then(|key| anchor(s, key)),
            target: s.pipe_target.and_then(|key| anchor(s, key)),
            cells,
            elbows: cells.iter().filter(|(_, [a, b])| a / 2 != b / 2).count(),
            held,
            message,
        }
    }
}

impl Host {
    pub(in crate::host) fn select_slot(&mut self, slot: u8) -> Result<(), CommandError> {
        if usize::from(slot) >= exa_protocol::HOTBAR_SLOTS {
            return Err(CommandError::Unavailable);
        }
        self.cancel_route();
        if !self
            .session
            .try_inventory(exa_protocol::InventoryCommand::Select { slot })
        {
            return Err(CommandError::Unavailable);
        }
        self.industry.queued_slot(slot);
        Ok(())
    }

    /// Use the latest enqueued slot for keys and wheel. Preserve the prior pending choice on failure.
    pub(crate) fn sync_slot(&self, input: &mut Input) {
        input.set_slot(
            self.industry
                .selection
                .unwrap_or(self.session.model.inventory.selected),
        );
    }

    pub(crate) fn cancel_route(&mut self) {
        self.industry.cancel(&mut self.session);
    }

    /// Sync only the tool flag. Controller::sync handles world and focus changes.
    pub(crate) fn sync_route(&mut self, input: &mut Input, context: &mut Context) {
        let active = self.refresh_route(input.view());
        if context.route_active != active {
            context.route_active = active;
            let out = input.sync(*context);
            debug_assert_eq!(out, Default::default());
        }
    }

    pub(super) fn refresh_route(&mut self, view: View) -> bool {
        let s = &mut self.session;
        if s.pipe_mode() {
            if self.industry.route_slot != Some(s.model.inventory.selected) {
                self.industry.cancel(s);
            } else {
                s.update_pipe_route(view.yaw, view.pitch);
            }
        }
        s.pipe_mode()
    }
}
