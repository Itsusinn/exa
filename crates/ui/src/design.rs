//! J page. Handle open_design Effects in the host before calling begin with a new scope.
//! Repeat show inside the HUD area. Finish and dispatch once after leaving run_with.
use crate::theme;
use egui::{Context, RawInput, Rect, Ui};
use exa_client_runtime::{
    audio::Cue,
    controller::{self, Intent},
    design::{self, Design, Phase, Report},
    industry,
    input::{self, Panel},
    settings::Paths,
    CommandError, Controller, Scope,
};
use exa_protocol::ColumnDesign;
use std::{io, path::PathBuf};

mod controls;
mod fields;
mod file;
mod layout;
mod profile;
#[cfg(test)]
mod tests;

use controls::{Button, Controls, Drawing};
use fields::Fields;
use file::FileOperation;
pub use file::{FileReply, FileTask, FileTicket};

struct Available {
    calculate: bool,
    cancel: bool,
    apply: bool,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
struct Stamp {
    scope: Scope,
    revision: Scope,
}

#[derive(Default)]
pub struct Designer {
    stamp: Option<Stamp>,
    frame: u64,
    epoch: u64,
    target: PathBuf,
    fields: Option<Fields>,
    pending: Option<file::Pending>,
    controls: Controls,
    build: Option<industry::Action>,
    selected: usize,
    notice: String,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Operation {
    Edit,
    Calculate,
    Cancel,
    Save,
    Import,
    Apply,
}

#[derive(Debug)]
pub enum Error {
    File(io::Error),
    Command(CommandError),
}

#[must_use]
pub struct Output {
    pub scope: Scope,
    pub ui: Option<controller::Ui>,
    pub cue: Option<Cue>,
    pub request: Option<Request>,
    pub error: Option<CommandError>,
    pub consumed: bool,
}

#[must_use]
pub struct Request {
    stamp: Stamp,
    frame: u64,
    draft: ColumnDesign,
    path: PathBuf,
    submission: Submission,
}

enum Submission {
    Edit(design::Action),
    Calculate(design::Action),
    Cancel(design::Action),
    Apply(design::Action),
    File(FileOperation),
}

impl Request {
    pub fn operation(&self) -> Operation {
        match self.submission {
            Submission::Edit(_) => Operation::Edit,
            Submission::Calculate(_) => Operation::Calculate,
            Submission::Cancel(_) => Operation::Cancel,
            Submission::Apply(_) => Operation::Apply,
            Submission::File(FileOperation::Save) => Operation::Save,
            Submission::File(FileOperation::Import) => Operation::Import,
        }
    }

    /// Call after presentation. Send Some to the background. None indicates completed foreground work.
    pub fn dispatch(
        self,
        page: &mut Designer,
        game: &mut Controller,
        paths: &Paths,
    ) -> Result<Option<FileTask>, Error> {
        let stale = || Error::Command(CommandError::Stale);
        let view = game.design().ok_or_else(stale)?;
        if page.frame != self.frame
            || page.stamp != Some(self.stamp)
            || game.frame().scope != self.stamp.scope
            || view.revision() != self.stamp.revision
            || view.draft() != &self.draft
            || page.target != self.path
            || paths.column_design != self.path
        {
            return Err(stale());
        }
        let op = self.operation();
        let action = match self.submission {
            Submission::File(operation) => {
                return page.start_file(&view, paths, operation).map(Some)
            }
            Submission::Edit(a)
            | Submission::Calculate(a)
            | Submission::Cancel(a)
            | Submission::Apply(a) => a,
        };
        page.apply(game, op, action)?;
        Ok(None)
    }
}

impl Designer {
    fn apply(
        &mut self,
        game: &mut Controller,
        op: Operation,
        action: design::Action,
    ) -> Result<(), Error> {
        game.apply_design(action).map_err(|error| {
            self.notice = "操作未受理，请核对当前设计和任务状态。".into();
            Error::Command(error)
        })?;
        let current = game.design().ok_or(Error::Command(CommandError::Stale))?;
        self.stamp = Some(Stamp {
            scope: game.frame().scope,
            revision: current.revision(),
        });
        self.controls.disarm();
        self.notice.clear();
        match op {
            Operation::Import => {
                self.fields = Some(Fields::from(current.draft()));
                self.epoch = self.epoch.wrapping_add(1);
                self.controls = Controls::default();
                self.notice = "已导入结构设计，计算结果仍独立。".into();
            }
            Operation::Apply => {
                self.notice = "建造设计已冻结。持蒸馏塔或回流蒸馏塔按 B 查看，右键放置。".into();
            }
            Operation::Calculate => self.selected = 0,
            _ => {}
        }
        Ok(())
    }
}

#[must_use]
pub struct Pass<'a> {
    page: &'a mut Designer,
    scope: Scope,
    view: Option<Design<'a>>,
    apply: Option<design::Action>,
    sound: bool,
    drawn: Option<Drawing>,
}

impl Designer {
    /// Call immediately on blur, exit or disconnect and close the Controller design page.
    pub fn reset(&mut self) {
        *self = Self {
            frame: self.frame.wrapping_add(1),
            epoch: self.epoch.wrapping_add(1),
            ..Self::default()
        };
    }

    /// On skipped presentation discard frame requests and hits but keep partial input and accepted file tasks.
    /// The next begin checks the Controller draft and revokes unsubmitted valid edits.
    pub fn discard_unpresented(&mut self) {
        self.frame = self.frame.wrapping_add(1);
        self.controls = Controls::default();
    }

    pub fn intent(&mut self, intent: &Intent<'_>) -> bool {
        if intent.inventory.is_some() || self.stamp.map(|s| s.scope) != Some(intent.scope) {
            return false;
        }
        self.controls.intent(intent.command)
    }

    pub fn begin<'a>(
        &'a mut self,
        game: &'a Controller,
        paths: &Paths,
        raw: &mut RawInput,
        sound: bool,
    ) -> Pass<'a> {
        let scope = game.frame().scope;
        let view = game.design().filter(|v| {
            let stamp = Stamp {
                scope,
                revision: v.revision(),
            };
            self.prepare(raw, paths, stamp, v.draft())
        });
        let mut apply = None;
        if let Some(v) = &view {
            let build = game.industry();
            let target = build.as_ref().and_then(|b| b.use_column(v.draft().clone()));
            if target != self.build {
                self.controls.invalidate_apply();
                self.build = target;
            }
            apply = build.as_ref().and_then(|b| v.use_column(b));
        } else {
            self.reset();
            raw.events.clear();
        }
        Pass {
            page: self,
            scope,
            view,
            apply,
            sound,
            drawn: None,
        }
    }

    fn prepare(
        &mut self,
        raw: &mut RawInput,
        paths: &Paths,
        stamp: Stamp,
        draft: &ColumnDesign,
    ) -> bool {
        self.frame = self.frame.wrapping_add(1);
        if !raw.focused || self.stamp.is_some_and(|s| s.scope != stamp.scope) {
            return false;
        }
        if self.stamp != Some(stamp) || self.target != paths.column_design {
            self.reset();
            self.stamp = Some(stamp);
            self.target.clone_from(&paths.column_design);
            self.fields = Some(Fields::from(draft));
            raw.events.clear();
        } else if self
            .fields
            .as_ref()
            .and_then(|f| f.read(draft))
            .is_some_and(|value| &value != draft)
        {
            // Commit valid changes after presentation. Drop local previews when the host skips a frame.
            // Never resend a request or redirect preview clicks to an older draft. Keep incomplete text.
            self.fields = Some(Fields::from(draft));
            self.epoch = self.epoch.wrapping_add(1);
            self.controls = Controls::default();
            self.notice = "上次编辑未提交，已恢复最近确认的参数。".into();
            raw.events.clear();
        }
        self.controls.input(raw);
        true
    }
}

impl Pass<'_> {
    pub fn show(&mut self, ui: &mut Ui, area: Rect) {
        if let Some(view) = &self.view {
            self.drawn = self.page.draw(
                ui,
                area,
                view.draft(),
                &view.report,
                Available {
                    calculate: view.calculate().is_some(),
                    cancel: view.cancel().is_some(),
                    apply: self.apply.is_some(),
                },
                self.drawn.take(),
            );
        }
    }

    pub fn finish(self, ctx: &Context) -> Output {
        let mut out = Output {
            scope: self.scope,
            ui: None,
            cue: None,
            request: None,
            error: None,
            consumed: true,
        };
        let page = self.page;
        let Some(view) = self.view else {
            out.ui = Some(controller::Ui::default());
            out.error = Some(CommandError::Stale);
            return out;
        };
        let Some(draw) = self.drawn else {
            page.controls = Controls::default();
            return out;
        };
        let draft = view.draft();
        let edited = draw.changed;
        let button = page.controls.finish(draw);
        if edited || matches!(button, Some(Button::Step(..))) {
            if let Some(pending) = &mut page.pending {
                pending.invalidate();
            }
        }
        if button.is_some() {
            ctx.request_repaint();
            out.cue = self.sound.then_some(Cue::Click);
        }
        if let Some(Button::Leave(panel)) = button {
            // The frame can still be discarded. Reset after confirmed navigation, retaining input and file tasks until then.
            out.ui = Some(controller::Ui {
                panel,
                ..Default::default()
            });
            return out;
        }
        let Some(fields) = &mut page.fields else {
            return out;
        };
        match button {
            Some(Button::Step(i, up)) => {
                if let Some(next) = fields.step(i, up, draft) {
                    *fields = next;
                }
            }
            Some(Button::Stage(i, _)) => page.selected = i,
            Some(Button::Jump(section)) => page.controls.jump(section),
            _ => {}
        }
        let value = fields.read(draft);
        let submission = match button {
            Some(Button::Cancel) => view.cancel().map(Submission::Cancel),
            Some(Button::Import) if value.is_some() => {
                Some(Submission::File(FileOperation::Import))
            }
            _ if (edited || matches!(button, Some(Button::Step(..))))
                && value.as_ref().is_some_and(|v| v != draft) =>
            {
                ctx.request_repaint();
                value.and_then(|d| view.edit(d)).map(Submission::Edit)
            }
            Some(Button::Calculate) if value.is_some() => {
                view.calculate().map(Submission::Calculate)
            }
            Some(Button::Save) if value.is_some() => Some(Submission::File(FileOperation::Save)),
            Some(Button::Apply) if value.is_some() => self.apply.map(Submission::Apply),
            _ => return out,
        };
        let Some(submission) = submission else {
            out.error = Some(CommandError::Unavailable);
            out.cue = None;
            return out;
        };
        out.request = page.stamp.map(|stamp| Request {
            stamp,
            frame: page.frame,
            draft: draft.clone(),
            path: page.target.clone(),
            submission,
        });
        out
    }
}
