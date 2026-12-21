//! 桌面线程将 Import 连同 Paths 副本移交读盘任务，只在帧间接收 Reply。
use super::{CommandError, Controller, Scope, Selection, Specs};
use exa_native_client::{design, settings::Paths};
use exa_protocol::ColumnDesign;
use std::io;

#[must_use]
pub struct Import {
    id: Scope,
    selected: Selection,
}

#[must_use]
pub struct Reply {
    request: Import,
    result: io::Result<ColumnDesign>,
}

impl Specs {
    pub(super) fn start_import(&mut self) -> Option<Import> {
        let selected = self.selection.as_ref()?;
        if !selected.kind.is_column() || self.pending.is_some() {
            return None;
        }
        let id = Scope::default();
        self.pending = Some(id);
        self.notice.clear();
        Some(Import {
            id,
            selected: selected.clone(),
        })
    }
}

impl Import {
    /// 仅在后台执行。复用 J 页的路径、大小上限、格式与结构校验。
    pub fn read(self, paths: &Paths) -> Reply {
        self.complete(design::read(paths))
    }

    /// 任务未能启动时也可回传 I/O 错误，以便重试。
    pub fn failed(self, error: io::Error) -> Reply {
        self.complete(Err(error))
    }

    fn complete(self, result: io::Result<ColumnDesign>) -> Reply {
        Reply {
            request: self,
            result,
        }
    }
}

#[derive(Debug)]
pub enum ImportError {
    File(io::Error),
    Build(CommandError),
}

impl Reply {
    fn unpack(self, page: &mut Specs) -> Result<(Selection, ColumnDesign), ImportError> {
        let Import { id, selected } = self.request;
        if page.pending != Some(id) || page.selection.as_ref() != Some(&selected) {
            return Err(ImportError::Build(CommandError::Stale));
        }
        page.pending = None;
        self.result.map(|d| (selected, d)).map_err(|error| {
            page.notice = format!("导入失败，已保留原规格。{error}");
            ImportError::File(error)
        })
    }

    /// 成功时直接更新建造结构，保持 B 页打开，不访问设计器草稿或求解任务。
    pub fn dispatch(self, page: &mut Specs, game: &mut Controller) -> Result<(), ImportError> {
        let (mut selected, design) = self.unpack(page)?;
        let action = game.industry().and_then(|b| {
            let current = Selection::from_build(&b, game.frame().rotation)?;
            (current == selected)
                .then(|| b.use_column(design.clone()))
                .flatten()
        });
        let result = action
            .ok_or(CommandError::Stale)
            .and_then(|a| game.apply_build(a));
        result.map_err(|error| {
            page.notice = "目标或规格已变化，未导入设计。".into();
            ImportError::Build(error)
        })?;
        selected.column = Some(design);
        page.selection = Some(selected);
        page.controls = Default::default();
        page.notice.clear();
        Ok(())
    }
}
