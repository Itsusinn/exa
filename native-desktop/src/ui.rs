//! 领域界面接入点。现在只用标题栏提示状态，启动页绘制底色。
use exa_native_client::{
    controller::Intent,
    input::{Capture, Command, Panel},
    Flow, Frame,
};
use wgpu as w;
use winit::{
    event::{ElementState, WindowEvent},
    window::Window,
};

pub trait Overlay {
    fn event(&mut self, event: &WindowEvent) -> bool;
    fn editing(&self) -> bool;
    fn cancel_route(&mut self);
    fn intent(&mut self, intent: Intent<'_>);
    fn background(&self, encoder: &mut w::CommandEncoder, color: &w::TextureView);
    fn draw(
        &mut self,
        frame: Frame<'_>,
        encoder: &mut w::CommandEncoder,
        color: &w::TextureView,
        size: [u32; 2],
        dpi: f64,
    );
}

#[derive(Default)]
pub struct Status {
    title: String,
    notice: String,
    cursor: Option<[f64; 2]>,
}

impl Status {
    pub fn warn(&mut self, message: String) {
        eprintln!("{message}");
        self.notice = message;
    }

    pub fn title(&mut self, window: &Window, f: &Frame<'_>, capture: Capture) {
        let hint = match f.flow {
            Flow::Home => "首页待接入，请用启动参数进入世界",
            Flow::Entering => "进入中，按 Esc 取消",
            Flow::Stopping => "正在断开并等待保存",
            Flow::Exited => "退出",
            Flow::World if f.world.dead() => "角色已死亡",
            Flow::World if capture == Capture::Captured => "按 Esc 释放鼠标",
            Flow::World => "左击画面控制视角",
        };
        let next = format!("exa · {hint}  {}  {}", f.status, self.notice);
        if next != self.title {
            window.set_title(&next);
            self.title = next;
        }
    }
}

impl Overlay for Status {
    fn event(&mut self, event: &WindowEvent) -> bool {
        match event {
            WindowEvent::CursorMoved { position, .. } => {
                self.cursor = Some([position.x, position.y])
            }
            WindowEvent::CursorLeft { .. } => self.cursor = None,
            WindowEvent::MouseInput {
                state: ElementState::Pressed,
                ..
            } => self.notice.clear(),
            WindowEvent::KeyboardInput { event, .. }
                if event.state.is_pressed() && !event.repeat =>
            {
                self.notice.clear()
            }
            _ => {}
        }
        false
    }

    fn editing(&self) -> bool {
        false
    }

    fn cancel_route(&mut self) {}

    fn intent(&mut self, intent: Intent<'_>) {
        if !matches!(intent.command, Command::Open(Panel::Pause)) {
            self.warn(format!("此操作的界面尚未接入 {:?}", intent.command));
        }
    }

    fn background(&self, encoder: &mut w::CommandEncoder, color: &w::TextureView) {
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

    fn draw(
        &mut self,
        _frame: Frame<'_>,
        _encoder: &mut w::CommandEncoder,
        _color: &w::TextureView,
        _size: [u32; 2],
        _dpi: f64,
    ) {
    }
}
