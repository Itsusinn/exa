//! Only built for facility tests. Bypass input capture and use production projection and tickets.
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
