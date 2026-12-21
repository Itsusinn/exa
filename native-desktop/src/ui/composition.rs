//! 获取交换链纹理后才运行 egui。空帧也交给绘制器处理图集释放。
use super::Status;
use anyhow::Result;
use exa_native_client::{Flow, Frame};
use exa_native_ui::{painter::Painter, Output};
use wgpu as w;

pub(crate) struct Overlay {
    pub output: Output,
    pub menu_drawn: bool,
}

impl Status {
    /// 独立的菜单背景入口，与世界场景共用表面、编码器和提交。
    pub fn background(&self, encoder: &mut w::CommandEncoder, color: &w::TextureView) {
        let _pass = encoder.begin_render_pass(&w::RenderPassDescriptor {
            color_attachments: &[Some(w::RenderPassColorAttachment {
                view: color,
                depth_slice: None,
                resolve_target: None,
                ops: w::Operations {
                    load: w::LoadOp::Clear(w::Color {
                        r: 0.028,
                        g: 0.056,
                        b: 0.072,
                        a: 1.,
                    }),
                    store: w::StoreOp::Store,
                },
            })],
            ..Default::default()
        });
    }

    pub fn draw(
        &mut self,
        frame: Frame<'_>,
        painter: &mut Painter,
        encoder: &mut w::CommandEncoder,
        color: &w::TextureView,
        size: [u32; 2],
        dpi: f64,
    ) -> Result<Overlay> {
        let mut output = self.run(&frame, size, dpi);
        let menu_drawn = matches!(frame.flow, Flow::Home | Flow::Entering)
            && output.consumed
            && !output.full.shapes.is_empty();
        painter.paint(&self.context, &mut output.full, encoder, color)?;
        Ok(Overlay { output, menu_drawn })
    }
}
