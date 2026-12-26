//! Return all side effects to the host after the final egui layout pass of a frame.
use egui::{Context, FullOutput, RawInput, Ui};
use exa_client_runtime::{
    audio::Cue,
    controller,
    input::{Focus, Panel},
    settings::{Mode, Settings, Startup},
    Flow, Frame,
};

mod bindings;
mod layout;
mod navigation;
mod preferences;
#[cfg(test)]
mod tests;

use navigation::Navigation;

#[derive(Debug, PartialEq)]
pub enum Action {
    /// Call Controller::start with arguments frozen at confirmation.
    Start(Box<Startup>),
    /// Includes cancellation while busy and returning home from pause.
    Disconnect,
    RequestExit,
    /// Pass values to Controller::apply_settings and the original SettingsFile to preserve unknown fields.
    Settings(Settings),
}

#[must_use]
pub struct Output {
    pub full: FullOutput,
    pub action: Option<Action>,
    pub cue: Option<Cue>,
    /// The menu owns this batch including the closing click.
    pub consumed: bool,
    /// Apply Some via Controller::set_ui. Preserve other game panels on None.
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

/// Keep paths and TLS diagnostics in the session. Use the same brief
/// guidance in the menu and the desktop title without affecting retries.
pub fn connection_feedback(status: &str) -> &str {
    let reason = status.strip_prefix("Connection failed: ").unwrap_or(status);
    if reason.starts_with("read server certificate:") {
        "证书读取失败，请检查路径。"
    } else if reason.starts_with("load server certificate:") {
        "请选择有效的 DER 证书。"
    } else if reason.starts_with("the cryptographic handshake failed:")
        && (reason.contains("invalid peer certificate") || reason.contains("UnknownIssuer"))
    {
        "请核对服务器证书后重试。"
    } else {
        status
    }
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
    listening: Option<exa_client_runtime::input::Binding>,
    binding_notice: String,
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
            listening: None,
            binding_notice: String::new(),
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

    /// Navigation labels and hit areas in logical points, including editors whose
    /// captions are drawn outside the widget and controls with no current value.
    pub fn visible_controls(&self) -> impl Iterator<Item = (&'static str, egui::Rect)> + '_ {
        self.navigation.rows.iter().filter_map(|row| {
            let rect = row.rect.intersect(self.navigation.viewport);
            rect.is_positive().then_some((row.label, rect))
        })
    }

    pub fn focused_label(&self) -> Option<&'static str> {
        self.navigation
            .rows
            .get(self.navigation.selected)
            .filter(|_| self.navigation.focus != Focus::None)
            .map(|row| row.label)
    }

    /// Receive the host save result. Keep preferences for retry on failure.
    pub fn saved(&mut self, result: std::io::Result<bool>) {
        self.save_error = result.err().map(|e| {
            format!(
                "设置未保存。{}",
                exa_client_runtime::settings::save_feedback(&e)
            )
        });
    }

    pub fn error(&mut self, message: impl Into<String>) {
        self.change(Panel::Home);
        self.feedback = message.into();
    }

    /// Sync before dispatch. Hide startup only when production Controller reports World.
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
                    let status = connection_feedback(frame.status);
                    self.feedback = match status.strip_prefix("Connection failed: ") {
                        Some(reason) => format!("连接失败。{reason}"),
                        None => status.to_owned(),
                    };
                }
                self.cancelled = false;
            }
            _ => {}
        }
    }

    /// Handle only Open(Pause) from Controller. Do not replay the triggering Escape.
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
            self.cancel_binding();
            self.page = page;
            self.navigation.enter(page);
            self.opened = None;
            self.feedback.clear();
        }
    }

    pub fn run(&mut self, ctx: &Context, raw: RawInput, frame: &Frame<'_>) -> Output {
        self.run_with(ctx, raw, frame, |_| {})
    }

    /// Draw the game UI in the same egui frame. The callback can repeat only while the menu is hidden.
    pub fn run_with(
        &mut self,
        ctx: &Context,
        raw: RawInput,
        frame: &Frame<'_>,
        world: impl FnMut(&mut Ui),
    ) -> Output {
        self.run_with_background(ctx, raw, frame, |_| {}, world)
    }

    /// Lay out world text first on every pass so meters remain visible behind pause and settings.
    /// The background receives no input. Run world HUD only with menus hidden.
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
        let before = self.settings.clone();
        if !focused {
            self.cancel_binding();
        }
        if let Some(binding) = self.listening {
            self.capture_binding(binding, &mut raw);
        }
        let mut click = None;
        if visible
            && self.navigation.keys(ctx, &mut raw)
            && self.page != Panel::Home
            && self.flow != Flow::Stopping
        {
            click = Some(Click::Back);
        }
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
                Panel::Bindings => self.change(Panel::Pause),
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
