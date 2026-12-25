//! J owns only the current login draft. Session handles solving, request IDs and late receipts.
//! Edits and imports preserve active solver parameters. Charts and stage tables read report.
//! The reboiler comes last. Diameter affects construction only. Structural validity does not imply convergence.
use super::{industry, CommandError, Flow, Host, Scope};
use crate::{input, settings::Paths};
use exa_client::session::Session;
use exa_protocol::{ColumnDesign, DistillationSpec};
use std::{io, path::PathBuf};

mod file;
mod report;
#[cfg(test)]
mod tests;

pub use report::{Phase, Report};

/// B can pass the result directly to Build::use_column without changing the J draft.
pub fn read(paths: &Paths) -> io::Result<ColumnDesign> {
    file::read(&paths.column_design)
}

#[derive(Default)]
pub(super) struct State {
    generation: u64,
    draft: ColumnDesign,
    revision: Scope,
    send_failed: bool,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
struct Stamp {
    scope: Scope,
    revision: Scope,
}

/// After click validation send only path, original draft and revision to background work without borrowing the controller.
pub struct DesignFile {
    path: PathBuf,
    draft: ColumnDesign,
    stamp: Stamp,
}

impl DesignFile {
    pub fn save(self) -> io::Result<()> {
        file::save(&self.path, &self.draft)
    }

    /// Return the original import action. Dispatch rejects edits and page closures during disk access.
    pub fn import(self) -> io::Result<Action> {
        Ok(Action {
            stamp: self.stamp,
            operation: Operation::Edit(file::read(&self.path)?),
        })
    }
}

#[derive(Clone, Debug)]
pub struct Action {
    stamp: Stamp,
    operation: Operation,
}

#[derive(Clone, Debug)]
enum Operation {
    Edit(ColumnDesign),
    Calculate,
    Cancel,
    Apply(Box<industry::Action>),
}

#[derive(Debug)]
pub struct Design<'a> {
    stamp: Stamp,
    draft: &'a ColumnDesign,
    pub submitted: Option<&'a DistillationSpec>,
    pub report: Report<'a>,
}

impl Design<'_> {
    /// Check both display scope and this revision before file access. Reverting parameters cannot revive a revision.
    pub fn revision(&self) -> Scope {
        self.stamp.revision
    }

    pub fn draft(&self) -> &ColumnDesign {
        self.draft
    }

    fn action(&self, operation: Operation) -> Action {
        Action {
            stamp: self.stamp,
            operation,
        }
    }

    /// Convert edited kPa to Pa. Clamp the feed stage when reducing tray count.
    pub fn edit(&self, draft: ColumnDesign) -> Option<Action> {
        draft.valid().then(|| self.action(Operation::Edit(draft)))
    }

    /// Freeze the explicit save or import target without accessing disk.
    pub fn file(&self, paths: &Paths) -> DesignFile {
        DesignFile {
            path: paths.column_design.clone(),
            draft: self.draft.clone(),
            stamp: self.stamp,
        }
    }

    pub fn calculate(&self) -> Option<Action> {
        (!self.report.pending() && self.report.phase != Phase::WaitingForCancel)
            .then(|| self.action(Operation::Calculate))
    }

    pub fn cancel(&self) -> Option<Action> {
        self.report
            .pending()
            .then(|| self.action(Operation::Cancel))
    }

    pub fn use_column(&self, build: &industry::Build<'_>) -> Option<Action> {
        let action = build.use_column(self.draft.clone())?;
        Some(self.action(Operation::Apply(Box::new(action))))
    }
}

impl State {
    fn view<'a>(&'a self, scope: Scope, session: &'a Session) -> Option<Design<'a>> {
        if self.generation != session.generation || !session.distillation_open() {
            return None;
        }
        let submitted = session.distillation_spec();
        Some(Design {
            stamp: Stamp {
                scope,
                revision: self.revision,
            },
            draft: &self.draft,
            submitted,
            report: Report::observe(
                &self.draft.spec,
                submitted,
                session.distillation_pending(),
                session.distillation_cancel_pending(),
                session.distillation_reply(),
                if self.send_failed {
                    &session.distillation_message
                } else {
                    ""
                },
            ),
        })
    }

    fn close(&mut self, session: &mut Session) {
        if session.distillation_open() {
            session.close_distillation();
            self.send_failed = false;
            self.revision = Scope::default();
        }
        if self.generation != session.generation {
            *self = Self {
                generation: session.generation,
                ..Self::default()
            };
        }
    }
}

impl Host {
    fn design_available(&self) -> bool {
        self.flow == Flow::World
            && self.session.connected()
            && self.session.model.ready
            && self.session.model.hp > 0
            && !self.session.model.dead()
            && !self.seat_pending()
    }

    pub(crate) fn open_design(&mut self, scope: Scope) -> Result<(), CommandError> {
        if scope != self.scope {
            return Err(CommandError::Stale);
        }
        if !self.design_available() || self.session.distillation_open() {
            return Err(CommandError::Unavailable);
        }
        self.close_design();
        self.session
            .open_distillation()
            .then_some(())
            .ok_or(CommandError::Unavailable)
    }

    pub(crate) fn close_design(&mut self) {
        self.design.close(&mut self.session);
    }

    pub fn design(&self) -> Option<Design<'_>> {
        if !self.design_available() {
            return None;
        }
        self.design.view(self.scope, &self.session)
    }

    pub(crate) fn apply_design(
        &mut self,
        view: input::View,
        action: Action,
    ) -> Result<(), CommandError> {
        if !self.design_available() {
            return Err(CommandError::Unavailable);
        }
        self.apply_open_design(view, action)
    }

    fn apply_open_design(&mut self, view: input::View, action: Action) -> Result<(), CommandError> {
        let current = self
            .design
            .view(self.scope, &self.session)
            .ok_or(CommandError::Unavailable)?;
        if current.stamp != action.stamp {
            return Err(CommandError::Stale);
        }
        match action.operation {
            Operation::Edit(next) => self.design.draft = next,
            Operation::Calculate if current.calculate().is_some() => {
                self.design.send_failed = !self
                    .session
                    .calculate_distillation(self.design.draft.spec.clone());
                if self.design.send_failed {
                    return Err(CommandError::Unavailable);
                }
            }
            Operation::Cancel if self.session.distillation_pending() => {
                self.session.cancel_distillation();
            }
            Operation::Apply(build) => self.apply_build(view, *build)?,
            _ => return Err(CommandError::Stale),
        }
        self.design.revision = Scope::default();
        Ok(())
    }
}
