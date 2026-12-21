//! 仅在 facility 的测试构建挂载。绕过输入采集，沿用正式投影和票据。
use super::*;
use exa_native_client::industry::{Preview, Route};

impl Facility {
    pub(crate) fn test_frame(&mut self, frame: &Frame<'_>) -> Result<()> {
        self.sync(frame, None)?;
        Ok(())
    }

    pub(crate) fn test_guides(
        &mut self,
        model: &Model,
        p: Option<Preview>,
        route: &Route<'_>,
    ) -> Result<()> {
        if self.project(model, p, route)? {
            self.revision.overlay = serial();
        }
        Ok(())
    }
}
