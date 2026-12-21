//! 获取交换链纹理后才运行 egui。空帧也交给绘制器处理图集释放。
use super::{world::Request, Status};
use anyhow::Result;
use exa_native_client::{Controller, Flow};
use exa_native_ui::{painter::Painter, Output};
use wgpu as w;

pub(crate) struct Overlay {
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
        size: [u32; 2],
        dpi: f64,
    ) -> Result<Overlay> {
        // 控件可在 run 内切页。保留布局入口状态，字形在 paint 消费前读取。
        #[cfg(feature = "window-check")]
        let (page, focus, scale) = (
            self.menu.panel(),
            self.menu.focused_label(),
            self.file.values.scale,
        );
        #[cfg(feature = "window-check")]
        let (panel, editing, consumes) = (self.check_panel(), self.editing(), self.consumes());
        let (mut output, request) = self.layout(game, size, dpi);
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
        painter.paint(&self.context, &mut output.full, encoder, color)?;
        Ok(Overlay {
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
