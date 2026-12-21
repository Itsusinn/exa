use super::{input, Context, Controller, Destination, Effects, Flow, Host, Input};
use crate::settings::{Mode, Settings, SettingsFile, Startup};
use exa_protocol::GameMode;
use std::{io, path::PathBuf};

impl Controller {
    /// 启动时读取一次偏好。SettingsFile 留给菜单修改和显式保存。
    pub fn open(start: &Startup, mode: input::Mode) -> io::Result<(Self, SettingsFile)> {
        let settings = start.open_settings()?;
        let mode = if start.launch.capture.is_some() {
            input::Mode::Virtual
        } else {
            mode
        };
        let mut input = Input::new(mode);
        input.set_sensitivity(settings.values.sensitivity());
        let mut game = Self {
            host: Host::default(),
            input,
            context: Context::default(),
            menu_draws: 0,
            deferred: None,
            demo_yaw: 0.,
            fov: settings.values.fov() as f32,
        };
        let initial = game.start(start, start.launch.mode)?;
        debug_assert_eq!(initial, Effects::default());
        Ok((game, settings))
    }

    pub fn apply_settings(&mut self, settings: &Settings) {
        self.input.set_sensitivity(settings.sensitivity());
        self.fov = settings.fov() as f32;
    }

    /// 在首次菜单绘制前可指定隔离身份。普通游玩默认沿用 Session 的持久 UUID。
    pub fn set_identity_path(&mut self, path: PathBuf) -> bool {
        self.host.set_identity_path(path)
    }

    /// 菜单确认或重连。多人地址、名字、证书按本次确认值冻结。
    pub fn start(&mut self, start: &Startup, mode: Mode) -> io::Result<Effects<'static>> {
        if self.host.frame().flow == Flow::Exited {
            return Ok(Effects::default());
        }
        let launch = &start.launch;
        let destination = match mode {
            Mode::Menu => return Ok(self.disconnect()),
            Mode::Demo => {
                self.demo_yaw = launch.yaw_radians.rem_euclid(std::f64::consts::TAU) as f32;
                Destination::Demo
            }
            Mode::Sandbox | Mode::Survival => Destination::Singleplayer {
                save: start.paths.world(mode == Mode::Survival).to_owned(),
                name: launch.name.clone(),
                mode: if mode == Mode::Survival {
                    GameMode::Survival
                } else {
                    GameMode::Sandbox
                },
            },
            Mode::Multiplayer => Destination::Multiplayer {
                address: launch.server.clone(),
                name: launch.name.clone(),
                certificate: launch
                    .certificate
                    .to_str()
                    .ok_or_else(|| {
                        io::Error::new(io::ErrorKind::InvalidInput, "证书路径不是有效文本")
                    })?
                    .to_owned(),
            },
        };
        self.deferred = None;
        if mode != Mode::Demo && self.menu_draws < 2 {
            self.host.disconnect();
            self.deferred = Some(destination);
        } else {
            self.host.enter(destination);
        }
        Ok(self.sync())
    }

    /// 只在菜单及背景实际绘制完成后回报。模拟帧、最小化和重绘请求均不计数。
    pub fn menu_presented(&mut self) -> Effects<'static> {
        if matches!(self.frame().flow, Flow::Home | Flow::Entering) && self.menu_draws < 2 {
            self.menu_draws += 1;
            if self.menu_draws == 2 {
                if let Some(destination) = self.deferred.take() {
                    self.host.enter(destination);
                }
            }
        }
        self.sync()
    }

    pub fn disconnect(&mut self) -> Effects<'static> {
        self.deferred = None;
        self.host.disconnect();
        self.sync()
    }

    pub fn request_exit(&mut self) -> Effects<'static> {
        self.deferred = None;
        self.host.request_exit();
        self.sync()
    }
}
