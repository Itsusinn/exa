//! 单一界面帧。所有副作用在 egui 完成最后一遍布局后交还宿主。
use egui::{Context, FullOutput, RawInput, Ui};
use exa_native_client::{
    audio::Cue,
    controller,
    input::{Focus, Panel},
    settings::{Mode, Settings, Startup},
    Flow, Frame,
};

mod layout;
mod navigation;
mod preferences;
#[cfg(test)]
mod tests;

use navigation::Navigation;

#[derive(Debug, PartialEq)]
pub enum Action {
    /// 调用 Controller::start。启动参数在确认时冻结。
    Start(Box<Startup>),
    /// 包括忙碌页取消与暂停页返回首页。
    Disconnect,
    RequestExit,
    /// 将值交给 Controller::apply_settings 和原 SettingsFile，保留未知配置项。
    Settings(Settings),
}

#[must_use]
pub struct Output {
    pub full: FullOutput,
    pub action: Option<Action>,
    pub cue: Option<Cue>,
    /// 此批事件归菜单，包含关闭菜单的最后一次点击。
    pub consumed: bool,
    /// Some 表示需要同步到 Controller::set_ui。None 时保留其他游戏面板。
    pub ui: Option<controller::Ui>,
}

#[derive(Clone, Copy)]
enum Click {
    Open(Panel),
    Start(Mode),
    Back,
    Disconnect,
    Exit,
    Retry,
}

pub struct Menu {
    startup: Startup,
    name: String,
    server: String,
    certificate: String,
    settings: Settings,
    page: Panel,
    flow: Flow,
    navigation: Navigation,
    feedback: String,
    save_error: Option<String>,
    cancelled: bool,
    opened: Option<f64>,
}

impl Menu {
    pub fn new(start: &Startup, settings: &Settings) -> Self {
        Self {
            startup: start.clone(),
            name: start.launch.name.clone(),
            server: start.launch.server.clone(),
            certificate: start
                .launch
                .certificate
                .to_str()
                .unwrap_or_default()
                .to_owned(),
            settings: settings.clone(),
            page: Panel::Home,
            flow: Flow::Home,
            navigation: Navigation::default(),
            feedback: String::new(),
            save_error: None,
            cancelled: false,
            opened: None,
        }
    }

    pub fn panel(&self) -> Panel {
        self.page
    }

    pub fn visible(&self) -> bool {
        self.page != Panel::None
    }

    pub fn focused_label(&self) -> Option<&'static str> {
        self.navigation
            .rows
            .get(self.navigation.selected)
            .filter(|_| self.navigation.focus != Focus::None)
            .map(|row| row.label)
    }

    /// 接收宿主的保存结果。失败后保留当前偏好供重试。
    pub fn saved(&mut self, result: std::io::Result<bool>) {
        self.save_error = result.err().map(|e| format!("设置未保存。{e}"));
    }

    pub fn error(&mut self, message: impl Into<String>) {
        self.change(Panel::Home);
        self.feedback = message.into();
    }

    /// 事件分派前同步。只有生产控制器报告 World 才隐藏启动页。
    pub fn sync(&mut self, frame: &Frame<'_>) {
        let previous = self.flow;
        self.flow = frame.flow;
        match frame.flow {
            Flow::World if previous != Flow::World => self.change(Panel::None),
            Flow::Exited => self.change(Panel::None),
            Flow::Entering | Flow::Stopping => self.change(Panel::Busy),
            Flow::Home if previous != Flow::Home || self.page == Panel::Busy => {
                self.change(Panel::Home);
                if frame.local_error || !self.cancelled {
                    self.feedback = match frame.status.strip_prefix("Connection failed: ") {
                        Some(reason) => format!("连接失败。{reason}"),
                        None => frame.status.to_owned(),
                    };
                }
                self.cancelled = false;
            }
            _ => {}
        }
    }

    /// 仅响应 Controller 给出的 Open(Pause)，不要再投递触发它的 Esc。
    pub fn pause(&mut self) -> Option<controller::Ui> {
        if self.flow == Flow::World && !self.visible() {
            self.change(Panel::Pause);
            Some(self.ui())
        } else {
            None
        }
    }

    pub fn ui(&self) -> controller::Ui {
        controller::Ui {
            panel: self.page,
            focus: self.navigation.focus,
            ..Default::default()
        }
    }

    fn change(&mut self, page: Panel) {
        if self.page != page {
            self.page = page;
            self.navigation.enter(page);
            self.opened = None;
            self.feedback.clear();
        }
    }

    pub fn run(&mut self, ctx: &Context, raw: RawInput, frame: &Frame<'_>) -> Output {
        self.run_with(ctx, raw, frame, |_| {})
    }

    /// 在同一 egui 帧内绘制游戏界面。回调可被重入，仅在菜单隐藏时执行。
    pub fn run_with(
        &mut self,
        ctx: &Context,
        raw: RawInput,
        frame: &Frame<'_>,
        world: impl FnMut(&mut Ui),
    ) -> Output {
        self.run_with_background(ctx, raw, frame, |_| {}, world)
    }

    /// 每遍先排版场景文字，暂停和游戏内设置仍可看到背后的仪表。
    /// 背景不处理输入。只有菜单隐藏时才运行世界 HUD。
    pub fn run_with_background(
        &mut self,
        ctx: &Context,
        mut raw: RawInput,
        frame: &Frame<'_>,
        mut background: impl FnMut(&Context),
        mut world: impl FnMut(&mut Ui),
    ) -> Output {
        let previous = self.visible();
        self.sync(frame);
        let visible = self.visible();
        let focused = raw.focused;
        if !focused || previous && !visible {
            raw.events.clear();
        }
        let mut click = None;
        if visible
            && self.navigation.keys(ctx, &mut raw)
            && self.page != Panel::Home
            && self.flow != Flow::Stopping
        {
            click = Some(Click::Back);
        }
        let before = self.settings.clone();
        let full = ctx.run_ui(raw, |ui| {
            background(ui.ctx());
            if visible {
                let next = self.layout(ui, frame);
                if click.is_none() && focused && ui.ctx().current_pass_index() == 0 {
                    click = next;
                }
            } else {
                world(ui);
            }
        });
        let changed = before != self.settings;
        let acted = click.is_some();
        let mut action = click.and_then(|event| self.activate(event));
        if acted || changed {
            ctx.request_repaint();
        }
        if changed && action.is_none() {
            action = Some(Action::Settings(self.settings.clone()));
        }
        if !focused {
            self.navigation.focus = Focus::None;
        }
        Output {
            full,
            action,
            cue: (focused && self.settings.ui_sound && (acted || changed)).then_some(Cue::Click),
            consumed: previous || visible,
            ui: (previous || visible).then(|| self.ui()),
        }
    }

    fn activate(&mut self, event: Click) -> Option<Action> {
        match event {
            Click::Open(page) => self.change(page),
            Click::Start(mode) => {
                let mut startup = Box::new(self.startup.clone());
                startup.launch.mode = mode;
                if mode == Mode::Multiplayer {
                    let fields = [&self.server, &self.name, &self.certificate];
                    if let Some(index) = fields.iter().position(|value| value.trim().is_empty()) {
                        self.feedback = [
                            "请填写服务器地址与端口",
                            "请填写玩家名称",
                            "请指定服务器证书",
                        ][index]
                            .into();
                        self.navigation.target = Some(index);
                        return None;
                    }
                    startup.launch.server = self.server.trim().into();
                    startup.launch.name = self.name.trim().into();
                    startup.launch.certificate = self.certificate.trim().into();
                }
                self.cancelled = false;
                self.change(Panel::Busy);
                return Some(Action::Start(startup));
            }
            Click::Back => match self.page {
                Panel::Pause => self.change(Panel::None),
                Panel::Busy if self.flow == Flow::Entering => {
                    return self.activate(Click::Disconnect)
                }
                Panel::Settings if self.flow == Flow::World => self.change(Panel::Pause),
                Panel::SinglePlayer | Panel::Multiplayer | Panel::Settings => {
                    self.change(Panel::Home)
                }
                _ => {}
            },
            Click::Disconnect => {
                self.cancelled = true;
                self.change(Panel::Busy);
                return Some(Action::Disconnect);
            }
            Click::Exit => {
                self.change(Panel::Busy);
                return Some(Action::RequestExit);
            }
            Click::Retry => return Some(Action::Settings(self.settings.clone())),
        }
        None
    }
}
