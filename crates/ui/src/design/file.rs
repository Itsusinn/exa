//! Desktop owns workers and concurrency limits. Transfer ownership and receive results without blocking the foreground.
use super::{
    design, io, CommandError, Controller, Design, Designer, Error, Operation, Paths, Scope, Stamp,
};

#[derive(Clone, Copy, PartialEq, Eq)]
pub struct FileTicket(Scope);

pub(super) struct Pending {
    ticket: FileTicket,
    stamp: Stamp,
    save: bool,
    // Include local edits that produced no controller action. Reverting text cannot revive a click.
    pub edited: bool,
}

impl Pending {
    pub fn progress(&self) -> &'static str {
        if self.save {
            "正在保存点击时的设计…"
        } else if self.edited {
            "输入已变化，本次读取不会覆盖草稿。"
        } else {
            "正在导入设计…"
        }
    }
}

#[must_use]
pub struct FileTask {
    file: design::DesignFile,
    ticket: FileTicket,
    save: bool,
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
        op: Operation,
    ) -> Result<FileTask, Error> {
        let stamp = self.stamp.ok_or(Error::Command(CommandError::Stale))?;
        if self.pending.is_some() || !self.complete(view) {
            return Err(Error::Command(CommandError::Unavailable));
        }
        let ticket = FileTicket(Scope::default());
        let save = op == Operation::Save;
        self.pending = Some(Pending {
            ticket,
            stamp,
            save,
            edited: false,
        });
        self.notice.clear();
        self.controls.disarm();
        Ok(FileTask {
            file: view.file(paths),
            ticket,
            save,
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
            result: if self.save {
                self.file.save().map(|()| None)
            } else {
                self.file.import().map(Some)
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
        let view = game.design().ok_or_else(stale)?;
        if pending.edited
            || page.stamp != Some(pending.stamp)
            || game.frame().scope != pending.stamp.scope
            || view.revision() != pending.stamp.revision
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
                let what = if pending.save {
                    "保存失败，原文件保留"
                } else {
                    "导入失败，原草稿保留"
                };
                page.notice = format!("{what}。{error}");
                Err(Error::File(error))
            }
        }
    }
}
