//! Only built for facility tests. Bypass input capture and use production projection and tickets.
use super::*;
use exa_client_runtime::industry::{Preview, Route};
use exa_client_runtime::Frame;
use exa_client_session::session::Model;

impl Facility {
    pub(crate) fn test_frame(&mut self, frame: &Frame<'_>) -> Result<()> {
        self.sync(&frame.render(), None)?;
        Ok(())
    }

    pub(crate) fn test_guides(
        &mut self,
        model: &Model,
        p: Option<Preview>,
        route: &Route<'_>,
    ) -> Result<()> {
        if self.project(EquipmentView::new(model), p, route)? {
            self.revision.overlay = serial();
        }
        Ok(())
    }
}
