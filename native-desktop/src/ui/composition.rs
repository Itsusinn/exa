//! Run egui only after acquiring a swapchain texture. Pass empty frames to the painter for atlas cleanup.
use super::{world::Request, Status};
use anyhow::Result;
use exa_native_client::{Controller, Flow};
use exa_native_ui::{painter::Painter, Output};
use wgpu as w;

pub(crate) struct Overlay {
    pub glyph_quads: usize,
    pub output: Output,
    pub request: Option<Request>,
    pub menu_drawn: bool,
    #[cfg(feature = "window-check")]
    pub page: exa_native_client::input::Panel,
    #[cfg(feature = "window-check")]
    pub focus: Option<&'static str>,
    #[cfg(feature = "window-check")]
    pub scale: exa_native_client::settings::UiScale,
    #[cfg(feature = "window-check")]
    pub layout: crate::check::menu::Layout,
    #[cfg(feature = "window-check")]
    pub world: crate::check::world::Layout,
    #[cfg(feature = "window-check")]
    pub hud_request: bool,
    #[cfg(feature = "window-check")]
    pub industry: crate::check::industry::Layout,
    #[cfg(feature = "window-check")]
    pub utility: crate::check::utility::Layout,
    #[cfg(feature = "window-check")]
    pub station: crate::check::station::Layout,
    #[cfg(feature = "window-check")]
    pub drawing: crate::check::industry::Drawing,
    #[cfg(feature = "window-check")]
    pub surface_ready: bool,
    #[cfg(feature = "window-check")]
    pub horizon: crate::check::horizon::Sample,
    #[cfg(feature = "window-check")]
    pub draws: Option<Box<exa_native_renderer::gpu::Draws>>,
    #[cfg(feature = "window-check")]
    pub bags: usize,
}

#[cfg(feature = "window-check")]
impl Overlay {
    pub fn check_items(&self) -> Option<&exa_native_client::inventory::Action> {
        match self.request.as_ref()? {
            Request::Items(r) => Some(r.action()),
            _ => None,
        }
    }

    pub fn check_craft(&self) -> Option<exa_native_client::crafting::Action> {
        match self.request.as_ref()? {
            Request::Craft(r) => Some(r.action()),
            _ => None,
        }
    }

    pub fn check_request(&self) -> &'static str {
        match self.request.as_ref() {
            None => "None",
            Some(Request::Hud(_)) => "Hud",
            Some(Request::Build(..)) => "Build",
            Some(Request::Inspection(_)) => "Inspection",
            Some(Request::Design(_)) => "Design",
            Some(_) => "Other",
        }
    }
}

impl Status {
    #[cfg(feature = "window-check")]
    pub fn check_panel(&self) -> exa_native_client::input::Panel {
        if self.menu.visible() {
            self.menu.panel()
        } else {
            self.world.ui.panel
        }
    }

    pub fn draw(
        &mut self,
        game: &mut Controller,
        painter: &mut Painter,
        encoder: &mut w::CommandEncoder,
        color: &w::TextureView,
        (size, dpi): ([u32; 2], f64),
        labels: crate::labels::Frame<'_>,
    ) -> Result<Overlay> {
        // Controls can change pages during run. Keep the entry state and read glyphs before paint consumes them.
        #[cfg(feature = "window-check")]
        let (page, focus, scale) = (
            self.menu.panel(),
            self.menu.focused_label(),
            self.file.values.scale,
        );
        #[cfg(feature = "window-check")]
        let (panel, editing, consumes) = (self.check_panel(), self.editing(), self.consumes());
        let background = crate::labels::begin(labels.mesh, labels.source.as_ref());
        let (mut output, request) = self.layout_with_background(game, size, dpi, background);
        let menu_drawn = matches!(game.frame().flow, Flow::Home | Flow::Entering)
            && output.consumed
            && !output.full.shapes.is_empty();
        #[cfg(feature = "window-check")]
        let layout = crate::check::menu::Layout::inspect(&output);
        #[cfg(feature = "window-check")]
        let world = crate::check::world::Layout::inspect(
            &output,
            panel,
            editing,
            consumes,
            game.frame().world.player_id,
        );
        #[cfg(feature = "window-check")]
        let industry = crate::check::industry::Layout::inspect(&output, panel, editing, consumes);
        #[cfg(feature = "window-check")]
        let utility = crate::check::utility::Layout::inspect(&output, panel, editing, consumes);
        #[cfg(feature = "window-check")]
        let station = if crate::check::station::active() {
            crate::check::station::Layout::inspect(&output, panel, consumes)
        } else {
            Default::default()
        };
        let glyph_quads = if let Some(depth) = labels.depth {
            painter.paint_with_world(
                &self.context,
                &mut output.full,
                encoder,
                color,
                depth,
                labels.mesh,
            )?
        } else {
            painter.paint(&self.context, &mut output.full, encoder, color)?;
            0
        };
        Ok(Overlay {
            glyph_quads,
            #[cfg(feature = "window-check")]
            industry,
            #[cfg(feature = "window-check")]
            utility,
            #[cfg(feature = "window-check")]
            station,
            #[cfg(feature = "window-check")]
            drawing: Default::default(),
            #[cfg(feature = "window-check")]
            surface_ready: false,
            #[cfg(feature = "window-check")]
            horizon: Default::default(),
            #[cfg(feature = "window-check")]
            draws: None,
            #[cfg(feature = "window-check")]
            bags: 0,
            #[cfg(feature = "window-check")]
            hud_request: matches!(&request, Some(Request::Hud(_))),
            #[cfg(feature = "window-check")]
            world,
            output,
            request,
            menu_drawn,
            #[cfg(feature = "window-check")]
            page,
            #[cfg(feature = "window-check")]
            focus,
            #[cfg(feature = "window-check")]
            scale,
            #[cfg(feature = "window-check")]
            layout,
        })
    }
}
