//! E opens a single device. Borrow current data and freeze the target and settings on each drawn button.
//! Device controls lack personal success receipts. Compare authoritative revisions and target fields. Use Session for connections.
use super::{inventory::Shortcut, Boundary, CommandError, Host, Scope};
use crate::input::View;
use exa_client_session::session::Session;
use exa_protocol::{AssemblyReport, Equipment, EquipmentKind as Kind, ThermalSettings};
use std::time::{Duration, Instant};

mod control;
mod instruments;
#[cfg(test)]
mod tests;

pub use control::{Change, Draft, Feedback};
pub use exa_client_session::presentation::{pump_hydraulic_power_w, PUMP_PRESSURE_PA};
pub use instruments::{Instruments, Port};

pub fn supporting_pipe(m: &exa_client_session::session::Model, device: &Equipment) -> bool {
    device.kind == Kind::PipeRack
        && m.terrain
            .equipment
            .at_cell(device.origin)
            .any(|other| other.kind == Kind::Pipe && other.origin == device.origin)
}

const WAIT: Duration = Duration::from_secs(2);

/// Inspection and utilities share a read-only target. Refresh after aiming again or reopening.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Target {
    pub id: u64,
    pub revision: u64,
    pub scope: Scope,
}

#[derive(Clone, Copy, Debug, PartialEq)]
struct Stamp {
    target: Target,
    view: View,
    edit: u64,
}

#[derive(Clone, Debug, PartialEq)]
enum Operation {
    Change(Change),
    Edit(ThermalSettings),
    Reload,
    Check,
}

#[derive(Clone, Debug, PartialEq)]
pub struct Action {
    stamp: Stamp,
    operation: Operation,
}

#[derive(Clone, Copy, Debug, PartialEq)]
pub enum Assembly<'a> {
    Unsupported,
    Idle,
    Waiting,
    Retry,
    /// Includes subsequent Stale responses. Complete connections do not prove operation or process validity.
    Report(&'a AssemblyReport),
    Invalidated,
}

struct Check {
    revision: u64,
    started: Instant,
}

impl Check {
    fn observe<'a>(
        &self,
        device: &Equipment,
        report: Option<&'a AssemblyReport>,
        now: Instant,
    ) -> Assembly<'a> {
        if device.revision != self.revision {
            return Assembly::Invalidated;
        }
        // Session filters request IDs, closed inspections and other hosts. Also verify device kind.
        match report {
            Some(r) if r.master_id == device.id && r.master_kind == device.kind => {
                Assembly::Report(r)
            }
            Some(_) => Assembly::Invalidated,
            None if now.duration_since(self.started) >= WAIT => Assembly::Retry,
            None => Assembly::Waiting,
        }
    }
}

pub(super) struct State {
    owner: Boundary,
    id: u64,
    kind: Kind,
    edit: u64,
    control: control::Control,
    check: Option<Check>,
}

impl State {
    fn matches(&self, owner: Boundary, device: &Equipment) -> bool {
        self.owner == owner && self.id == device.id && self.kind == device.kind
    }

    fn assembly<'a>(&self, s: &'a Session, device: &Equipment) -> Assembly<'a> {
        if !self.kind.is_column() && self.kind != Kind::HeatExchanger {
            Assembly::Unsupported
        } else if let Some(check) = &self.check {
            check.observe(device, s.assembly_report(), Instant::now())
        } else {
            Assembly::Idle
        }
    }
}

pub struct Inspection<'a> {
    stamp: Stamp,
    pub name: &'a str,
    /// Read configuration, contents, internal energy and design from the same device. Display instruments() values.
    pub device: &'a Equipment,
    pub supporting_pipe: bool,
    pub draft: Option<&'a Draft>,
    pub feedback: &'a Feedback,
    pub assembly: Assembly<'a>,
    /// A general session notice cannot establish the outcome of this control.
    pub error: &'a str,
}

impl Inspection<'_> {
    pub fn target(&self) -> Target {
        self.stamp.target
    }

    fn action(&self, operation: Operation) -> Action {
        Action {
            stamp: self.stamp,
            operation,
        }
    }

    pub fn check_assembly(&self) -> Option<Action> {
        (!matches!(self.assembly, Assembly::Unsupported | Assembly::Waiting))
            .then(|| self.action(Operation::Check))
    }
}

impl Host {
    fn aimed(&self, view: View) -> Option<&Equipment> {
        if self.inventory(view)?.chest().is_some()
            || !self.industry.selection_ready(&self.session)
            || self.session.model.hp <= 0
            || !view.yaw.is_finite()
            || !view.pitch.is_finite()
        {
            return None;
        }
        self.session.equipment_target(view.yaw, view.pitch)
    }

    pub(crate) fn open_inspection(
        &mut self,
        scope: Scope,
        view: View,
        shortcut: &Shortcut,
    ) -> Result<(), CommandError> {
        let Shortcut::Inspect { id, revision } = *shortcut else {
            return Err(CommandError::Unavailable);
        };
        let d = self.aimed(view).ok_or(CommandError::Unavailable)?;
        if scope != self.scope || d.id != id || d.revision != revision {
            return Err(CommandError::Stale);
        }
        self.inspection = Some(State {
            owner: self.boundary(),
            id,
            kind: d.kind,
            edit: 0,
            control: control::Control::new(d),
            check: None,
        });
        self.session.clear_assembly();
        Ok(())
    }

    pub(crate) fn close_inspection(&mut self) {
        if self.inspection.take().is_some() {
            self.session.clear_assembly();
        }
    }

    fn inspected(&self, view: View) -> Option<(&State, &Equipment)> {
        let state = self.inspection.as_ref()?;
        let d = self.aimed(view)?;
        state.matches(self.boundary(), d).then_some((state, d))
    }

    pub fn inspection_target(&self, view: View) -> Option<Target> {
        let (_, d) = self.inspected(view)?;
        Some(Target {
            scope: self.scope,
            id: d.id,
            revision: d.revision,
        })
    }

    pub fn inspection(&self, view: View) -> Option<Inspection<'_>> {
        let (state, device) = self.inspected(view)?;
        let m = &self.session.model;
        Some(Inspection {
            stamp: Stamp {
                target: Target {
                    scope: self.scope,
                    id: device.id,
                    revision: device.revision,
                },
                view,
                edit: state.edit,
            },
            name: crate::item_name(m, device.kind.item_id()),
            device,
            supporting_pipe: supporting_pipe(m, device),
            draft: state.control.draft.as_ref(),
            feedback: &state.control.feedback,
            assembly: state.assembly(&self.session, device),
            error: &m.container_error,
        })
    }

    pub(super) fn refresh_inspection(&mut self) {
        let Some(state) = &mut self.inspection else {
            return;
        };
        let [yaw, pitch] = self.rotation;
        let Some(d) = self.session.equipment_target(yaw, pitch) else {
            self.close_inspection();
            return;
        };
        if d.id != state.id || d.kind != state.kind || self.session.model.hp <= 0 {
            self.close_inspection();
            return;
        }
        state.control.observe(d, Instant::now());
    }

    pub(crate) fn apply_inspection(
        &mut self,
        view: View,
        action: Action,
    ) -> Result<(), CommandError> {
        self.session
            .flush_container_close()
            .map_err(CommandError::NotSent)?;
        let current = self.inspection(view).ok_or(CommandError::Unavailable)?;
        if !current.accepts(&action) {
            return Err(CommandError::Stale);
        }
        let thermal = current.device.thermal.clone();
        let state = self.inspection.as_mut().ok_or(CommandError::Unavailable)?;
        let Target { id, revision, .. } = action.stamp.target;
        let s = &mut self.session;
        state.edit = state.edit.wrapping_add(1);
        match action.operation {
            Operation::Check => {
                // Clear prior waits before retrying to avoid stale pending state on enqueue failure. Session assigns request IDs.
                state.check = None;
                s.clear_assembly();
                s.check_assembly(id, revision, view.yaw, view.pitch);
                if !s.assembly_pending() {
                    return Err(CommandError::Unavailable);
                }
                state.check = Some(Check {
                    revision,
                    started: Instant::now(),
                });
            }
            Operation::Edit(settings) => state.control.load(revision, settings),
            Operation::Reload => {
                state
                    .control
                    .load(revision, thermal.ok_or(CommandError::Stale)?);
            }
            Operation::Change(change) => {
                if !change.send(s, action.stamp) {
                    return Err(CommandError::Unavailable);
                }
                state
                    .control
                    .sent(revision, change, thermal, Instant::now());
            }
        }
        Ok(())
    }
}
