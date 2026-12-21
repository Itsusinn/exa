//! 桌面持有线程与并发额度。前台只转移所有权和验收结果，不等待磁盘。
use super::{
    design, io, CommandError, Controller, Design, Designer, Error, Operation, Paths, Scope, Stamp,
};

#[derive(Clone, Copy, PartialEq, Eq)]
pub struct FileTicket(Scope);

pub(super) struct Pending {
    ticket: FileTicket,
    stamp: Stamp,
    save: bool,
    // 包括未能生成控制器操作的局部编辑。改回相同文本也不能复用旧点击。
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
    /// 在线程取得任务所有权前留存，启动失败或通道中断时使用。
    pub fn ticket(&self) -> FileTicket {
        self.ticket
    }

    /// 仅后台执行。保存只写入派发时已验收的冻结设计。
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
    /// 派发前可记录后台错误，包括已离开的页面。读取不消费回执或改变任务状态。
    pub fn error(&self) -> Option<&io::Error> {
        self.result.as_ref().err()
    }

    /// 帧间回交。旧回执不能清除新任务，普通重绘也不会使有效任务过期。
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
