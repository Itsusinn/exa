use super::{input, Context, Controller, Destination, Effects, Flow, Host, Input};
use crate::settings::{Mode, Settings, SettingsFile, Startup};
use exa_protocol::GameMode;
use std::{io, path::PathBuf};

impl Controller {
    /// Open a remote or demo controller. Retain SettingsFile for menu edits and explicit saves.
    pub fn open(start: &Startup, mode: input::Mode) -> io::Result<(Self, SettingsFile)> {
        Self::open_host(start, mode, Host::default())
    }

    /// Enable single-player with a host-provided loopback authority.
    pub fn open_with_launcher(
        start: &Startup,
        mode: input::Mode,
        launch: exa_client_session::local_server::Launcher,
    ) -> io::Result<(Self, SettingsFile)> {
        Self::open_host(start, mode, Host::with_launcher(launch))
    }

    fn open_host(
        start: &Startup,
        mode: input::Mode,
        host: Host,
    ) -> io::Result<(Self, SettingsFile)> {
        let settings = start.open_settings()?;
        let mode = if start.launch.capture.is_some() {
            input::Mode::Virtual
        } else {
            mode
        };
        let mut input = Input::new(mode);
        input.set_sensitivity(settings.values.sensitivity());
        input.set_bindings(settings.values.bindings);
        let mut game = Self {
            host,
            input,
            context: Context::default(),
            menu_draws: 0,
            deferred: None,
            demo_yaw: 0.,
            crosshair: Default::default(),
            preview_suppressed: false,
            gesture: None,
            observer: Default::default(),
            fov: settings.values.fov() as f32,
        };
        let initial = game.start(start, start.launch.mode)?;
        debug_assert_eq!(initial, Effects::default());
        Ok((game, settings))
    }

    pub fn bindings(&self) -> input::Bindings {
        self.input.bindings()
    }

    pub fn apply_settings(&mut self, settings: &Settings) {
        self.input.set_sensitivity(settings.sensitivity());
        self.input.set_bindings(settings.bindings);
        self.fov = settings.fov() as f32;
    }

    /// Override identity before the first menu draw for isolation. Normal play retains the persistent Session UUID.
    pub fn set_identity_path(&mut self, path: PathBuf) -> bool {
        self.host.set_identity_path(path)
    }

    /// Freeze multiplayer address, name and certificate on confirmation or reconnect.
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
                        io::Error::new(
                            io::ErrorKind::InvalidInput,
                            "certificate path is not valid text",
                        )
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

    /// Count completed menu and background draws only. Exclude simulation, minimization and redraw requests.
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
