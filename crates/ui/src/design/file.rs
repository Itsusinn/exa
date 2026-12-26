//! Desktop owns workers and concurrency limits. Transfer ownership and receive results without blocking the foreground.
use super::{
    design, io, CommandError, Controller, Design, Designer, Error, Operation, Paths, Scope, Stamp,
};

#[derive(Clone, Copy, PartialEq, Eq)]
pub(super) enum FileOperation {
    Save,
    Import,
}

#[derive(Clone, Copy, PartialEq, Eq)]
pub struct FileTicket {
    id: Scope,
    operation: FileOperation,
}

pub(super) struct Pending {
    ticket: FileTicket,
    stamp: Option<Stamp>,
}

impl Pending {
    // Even local changes that never reach the controller invalidate the reply.
    // Keep the ticket until delivery so editing back cannot revive an import.
    pub fn invalidate(&mut self) {
        self.stamp = None;
    }

    pub fn progress(&self) -> &'static str {
        match self.ticket.operation {
            FileOperation::Save => "正在保存点击时的设计…",
            FileOperation::Import if self.stamp.is_none() => "输入已变化，本次读取不会覆盖草稿。",
            FileOperation::Import => "正在导入设计…",
        }
    }
}

#[must_use]
pub struct FileTask {
    file: design::DesignFile,
    ticket: FileTicket,
}

#[must_use]
pub struct FileReply {
    ticket: FileTicket,
    result: io::Result<Option<design::Action>>,
}

impl Designer {
    fn complete(&self, view: &Design<'_>) -> bool {
        self.fields
            .as_ref()
            .and_then(|f| f.read(view.draft()))
            .as_ref()
            == Some(view.draft())
    }

    pub(super) fn start_file(
        &mut self,
        view: &Design<'_>,
        paths: &Paths,
        operation: FileOperation,
    ) -> Result<FileTask, Error> {
        let stamp = self.stamp.ok_or(Error::Command(CommandError::Stale))?;
        if self.pending.is_some() || !self.complete(view) {
            return Err(Error::Command(CommandError::Unavailable));
        }
        let ticket = FileTicket {
            id: Scope::default(),
            operation,
        };
        self.pending = Some(Pending {
            ticket,
            stamp: Some(stamp),
        });
        self.notice.clear();
        self.controls.disarm();
        Ok(FileTask {
            file: view.file(paths),
            ticket,
        })
    }
}

impl FileTask {
    /// Keep until worker ownership transfers in case startup or channel delivery fails.
    pub fn ticket(&self) -> FileTicket {
        self.ticket
    }

    /// Background only. Write the frozen design accepted at dispatch.
    pub fn run(self) -> FileReply {
        FileReply {
            ticket: self.ticket,
            result: match self.ticket.operation {
                FileOperation::Save => self.file.save().map(|()| None),
                FileOperation::Import => self.file.import().map(Some),
            },
        }
    }
}

impl FileTicket {
    pub fn failed(self, error: io::Error) -> FileReply {
        FileReply {
            ticket: self,
            result: Err(error),
        }
    }
}

impl FileReply {
    /// Record background errors even after leaving. Reading does not consume replies or change task state.
    pub fn error(&self) -> Option<&io::Error> {
        self.result.as_ref().err()
    }

    /// Deliver between frames. Stale replies cannot clear newer tasks and redraws preserve valid tasks.
    pub fn dispatch(
        self,
        page: &mut Designer,
        game: &mut Controller,
        paths: &Paths,
    ) -> Result<(), Error> {
        let stale = || Error::Command(CommandError::Stale);
        let pending = page
            .pending
            .take_if(|p| p.ticket == self.ticket)
            .ok_or_else(stale)?;
        let stamp = pending.stamp.ok_or_else(stale)?;
        let view = game.design().ok_or_else(stale)?;
        if page.stamp != Some(stamp)
            || game.frame().scope != stamp.scope
            || view.revision() != stamp.revision
            || page.target != paths.column_design
            || !page.complete(&view)
        {
            return Err(stale());
        }
        match self.result {
            Ok(Some(action)) => page.apply(game, Operation::Import, action),
            Ok(None) => {
                page.notice = format!("设计已保存到 {}", page.target.display());
                Ok(())
            }
            Err(error) => {
                let what = match self.ticket.operation {
                    FileOperation::Save => "保存失败，原文件保留",
                    FileOperation::Import => "导入失败，原草稿保留",
                };
                page.notice = format!("{what}。{error}");
                Err(Error::File(error))
            }
        }
    }
}
