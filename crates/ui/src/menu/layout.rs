use super::{Click, Menu, Navigation};
use crate::theme::{self, display, Role, ACCENT, DANGER, MUTED, PAPER};
use egui::{
    pos2, vec2, Align2, Color32, FontId, Rect, RichText, ScrollArea, TextEdit, Ui, UiBuilder,
};
use exa_client_runtime::{input::Panel, settings::Mode, Flow, Frame};

impl Menu {
    pub(super) fn layout(&mut self, root: &mut Ui, frame: &Frame<'_>) -> Option<Click> {
        let screen = root.max_rect();
        let compact = matches!(self.page, Panel::Home | Panel::Pause);
        let left = screen.width() * 0.08;
        let width = if compact { 264_f32 } else { 428_f32 }
            .min((screen.width() * 0.43).max(300.))
            .min(screen.width() - 2. * left);
        let top = (screen.height() * 0.08).min(64.);
        let origin = screen.min + vec2(left, top);
        let column = Rect::from_min_max(
            origin,
            pos2(origin.x + width, screen.bottom() - top.max(38.)),
        );
        theme::backdrop(
            root.painter(),
            screen,
            column.right(),
            self.flow == Flow::World,
        );
        let hints = match self.page {
            Panel::Home => "↑ ↓ 选择     Enter 确认",
            Panel::Pause => "↑ ↓ 选择    Enter 确认    Esc 继续",
            Panel::Bindings if self.listening.is_some() => "按下新键    Esc 取消",
            Panel::Bindings => "↑ ↓ 选择    Enter 改键    Esc 返回",
            Panel::Settings if width >= 290. => "← → 调整    PgUp / PgDn 翻页    Esc 返回",
            Panel::Busy => "",
            _ => "Tab 切换     Esc 返回",
        };
        self.navigation.footer = root.painter().text(
            column.left_bottom() + vec2(0., 7.),
            Align2::LEFT_TOP,
            hints,
            FontId::proportional(14.),
            MUTED,
        );
        self.navigation.rows.clear();
        let mut ui = root.new_child(UiBuilder::new().id_salt(self.page as u8).max_rect(column));
        ui.set_clip_rect(column);
        let now = ui.input(|i| i.time);
        let elapsed = now - *self.opened.get_or_insert(now);
        if self.settings.motion && elapsed < 0.13 {
            ui.set_opacity(0.68 + 0.32 * (elapsed / 0.13) as f32);
            ui.ctx().request_repaint();
        }
        let mut scroll = ScrollArea::vertical()
            .id_salt("菜单")
            .min_scrolled_height(1.)
            .animated(false)
            .auto_shrink([false, false]);
        if let Some(offset) = self.navigation.page_offset.take() {
            scroll = scroll.vertical_scroll_offset(offset);
        }
        let result = scroll.show(&mut ui, |ui| {
            ui.set_width((ui.available_width() - 12.).max(1.));
            let height = match self.page {
                Panel::Home => 334.,
                Panel::Pause if frame.demo => 420.,
                Panel::Pause => 366.,
                Panel::Busy => 180.,
                Panel::SinglePlayer | Panel::Multiplayer => 410.,
                _ => column.height(),
            };
            ui.add_space(((column.height() - height) * 0.5).max(0.));
            self.content(ui, frame)
        });
        self.navigation.viewport = result.inner_rect;
        self.navigation.offset = result.state.clamped_offset().y;
        self.navigation.max_offset = (result.content_size.y - result.inner_rect.height()).max(0.);
        self.navigation.finish(root.ctx(), self.page);
        result.inner
    }

    fn content(&mut self, ui: &mut Ui, frame: &Frame<'_>) -> Option<Click> {
        let title = match self.page {
            Panel::Home => "",
            Panel::Pause if frame.demo => "离线漫游",
            Panel::Pause => "游戏菜单",
            Panel::SinglePlayer => "单人游戏",
            Panel::Multiplayer => "多人游戏",
            Panel::Settings => "设置",
            Panel::Bindings => "按键绑定",
            Panel::Busy if self.flow == Flow::Stopping => "正在离开世界",
            Panel::Busy => "正在进入世界",
            _ => return None,
        };
        if self.page == Panel::Home {
            theme::logo(ui);
            ui.add_space(22.);
        } else {
            let top_gap = ui.available_rect_before_wrap().top() - ui.clip_rect().top();
            // Keep the note and first focused button together in the shortest viewport.
            let compact = (self.page == Panel::SinglePlayer
                || self.page == Panel::Pause && frame.demo)
                && ui.clip_rect().height() < 160.;
            let size = if compact { 24. } else { 30. };
            inset_label(
                ui,
                RichText::new(title).font(display(size)).color(PAPER),
                (1. - top_gap).clamp(0., 1.),
            );
            if !compact {
                ui.add_space(6.);
            }
        }
        if !self.feedback.is_empty() {
            note(ui, &self.feedback, DANGER);
        }
        let mut click = None;
        let nav = &mut self.navigation;
        macro_rules! button {
            ($label:literal, $role:ident, $event:expr) => {
                if nav.button(ui, $label, Role::$role) {
                    click = Some($event);
                }
            };
        }
        match self.page {
            Panel::Home => {
                button!("单人游戏", Primary, Click::Open(Panel::SinglePlayer));
                button!("多人游戏", Normal, Click::Open(Panel::Multiplayer));
                button!("设置", Normal, Click::Open(Panel::Settings));
                button!("退出游戏", Quiet, Click::Exit);
            }
            Panel::Pause => {
                if frame.demo {
                    note(ui, "只读场景 · 不联机，不存档", ACCENT);
                    button!("继续漫游", Primary, Click::Back);
                } else {
                    note(ui, "世界仍在运行", ACCENT);
                    button!("继续游戏", Primary, Click::Back);
                }
                button!("设置", Normal, Click::Open(Panel::Settings));
                button!("按键绑定", Normal, Click::Open(Panel::Bindings));
                button!("返回主菜单", Normal, Click::Disconnect);
                if frame.demo {
                    note(
                        ui,
                        "想采集、建造或战斗？\n选「单人游戏」或「多人游戏」。",
                        PAPER,
                    );
                }
                button!("退出游戏", Quiet, Click::Exit);
            }
            Panel::SinglePlayer => {
                let save = if self.startup.paths.save_override.is_some() {
                    "已指定存档路径。已有世界沿用原模式。"
                } else {
                    "两种模式分别存档，进入时自动继续。"
                };
                note(ui, save, MUTED);
                button!("沙盒世界", Primary, Click::Start(Mode::Sandbox));
                note(ui, "可飞行、传送和测试工业设备。复活时保留背包。", PAPER);
                button!("生存世界", Normal, Click::Start(Mode::Survival));
                note(ui, "角色永久死亡。遗物留在原地，任何人都能拾取。", DANGER);
                button!("返回", Quiet, Click::Back);
            }
            Panel::Multiplayer => {
                nav.field(ui, "服务器地址与端口", &mut self.server);
                nav.field(ui, "玩家名称", &mut self.name);
                nav.field(ui, "服务器证书 (.der)", &mut self.certificate);
                ui.add_space(6.);
                button!("连接服务器", Primary, Click::Start(Mode::Multiplayer));
                button!("返回", Quiet, Click::Back);
            }
            Panel::Settings | Panel::Bindings => {
                if self.page == Panel::Bindings {
                    super::bindings::rows(
                        ui,
                        nav,
                        &mut self.settings.bindings,
                        &mut self.listening,
                        &mut self.binding_notice,
                    );
                } else {
                    nav.preferences(ui, &mut self.settings);
                }
                if let Some(error) = &self.save_error {
                    note(ui, error, DANGER);
                    button!("重试保存", Normal, Click::Retry);
                }
                button!("返回", Quiet, Click::Back);
            }
            Panel::Busy => {
                let status = match frame.status {
                    "Connecting..." => "正在连接服务器…",
                    "Connected / 3D world" => "正在接收出生点附近的地形…",
                    "Disconnected" => "正在关闭连接…",
                    other => other,
                };
                note(ui, status, MUTED);
                if frame.flow == Flow::Entering {
                    button!("取消", Normal, Click::Disconnect);
                }
            }
            _ => {}
        }
        click
    }
}

fn note(ui: &mut Ui, text: &str, color: Color32) {
    inset_label(ui, RichText::new(text).size(16.).color(color), 0.);
}

// Reserve room for pixel rounding without changing wrap width or the next control's origin.
fn inset_label(ui: &mut Ui, text: RichText, top: f32) {
    let inset = vec2(1., top);
    let bounds = ui.available_rect_before_wrap().translate(inset);
    let mut child = ui.new_child(UiBuilder::new().max_rect(bounds));
    let label = child.label(text);
    ui.advance_cursor_after_rect(label.rect.translate(-inset));
}

impl Navigation {
    fn button(&mut self, ui: &mut Ui, label: &'static str, role: Role) -> bool {
        let response = theme::button(ui, label, role, None);
        self.record(label, &response, false);
        response.clicked()
    }

    fn field(&mut self, ui: &mut Ui, label: &'static str, value: &mut String) {
        let caption = ui.label(RichText::new(label).size(14.).color(MUTED));
        let response = ui
            .add(
                TextEdit::singleline(value)
                    .id_salt(label)
                    .margin(8)
                    .desired_width(f32::INFINITY),
            )
            .labelled_by(caption.id);
        self.record(label, &response, true);
    }
}
