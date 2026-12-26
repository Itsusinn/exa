use super::{finite, invalid, Settings, SettingsFile};
use std::{
    env,
    ffi::OsString,
    io,
    path::{Path, PathBuf},
    time::Duration,
};

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Mode {
    Menu,
    Demo,
    Sandbox,
    Survival,
    Multiplayer,
}

/// Use virtual input during capture. Wait for menu or world readiness, enough frames and an empty near queue.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Capture {
    pub path: PathBuf,
    pub frames: u16,
    pub wait_for_world: bool,
}

impl Capture {
    pub const TIMEOUT: Duration = Duration::from_secs(120);
}

#[derive(Clone, Debug, PartialEq)]
pub struct Launch {
    pub mode: Mode,
    pub server: String,
    pub name: String,
    pub certificate: PathBuf,
    pub yaw_radians: f64,
    pub capture: Option<Capture>,
    fov: Option<f64>,
    direct: bool,
}

impl Launch {
    /// Pass only game arguments with an optional leading --.
    /// CERT_PATH configures dedicated server output. The client uses --cert or its project default.
    pub fn parse(
        args: impl IntoIterator<Item = impl AsRef<str>>,
        project: &Path,
    ) -> io::Result<Self> {
        let mut launch = Self {
            mode: Mode::Menu,
            server: "127.0.0.1:9876".into(),
            name: "Explorer".into(),
            certificate: project.join("save/server.cert.der"),
            yaw_radians: 0.0,
            capture: None,
            fov: None,
            direct: false,
        };
        let mut survival = false;
        let mut path = None;
        let mut frames = 64;
        let mut args = args.into_iter().peekable();
        args.next_if(|s| s.as_ref() == "--");
        while let Some(arg) = args.next() {
            let key = arg.as_ref();
            let mut value = || {
                args.next()
                    .filter(|v| !v.as_ref().starts_with("--") && !v.as_ref().trim().is_empty())
                    .ok_or_else(|| invalid(format!("missing value for {key}")))
            };
            let bad = || invalid(format!("invalid value for {key}"));
            match key {
                "--demo" | "--singleplayer" | "--connect" => {
                    let mode = match key {
                        "--demo" => Mode::Demo,
                        "--singleplayer" => Mode::Sandbox,
                        _ => Mode::Multiplayer,
                    };
                    if launch.mode != Mode::Menu && launch.mode != mode {
                        return Err(invalid(
                            "choose exactly one of roaming, single-player and multiplayer",
                        ));
                    }
                    launch.mode = mode;
                }
                "--survival" => survival = true,
                "--server" => launch.server = value()?.as_ref().into(),
                "--name" => launch.name = value()?.as_ref().into(),
                "--cert" => launch.certificate = value()?.as_ref().into(),
                "--fov" => {
                    launch.fov = Some(finite(value()?.as_ref().parse().map_err(|_| bad())?, key)?)
                }
                "--yaw" => {
                    launch.yaw_radians =
                        finite(value()?.as_ref().parse().map_err(|_| bad())?, key)?.to_radians()
                }
                "--capture" => path = Some(PathBuf::from(value()?.as_ref())),
                "--capture-frames" => {
                    frames = value()?
                        .as_ref()
                        .parse::<i64>()
                        .map_err(|_| bad())?
                        .clamp(1, 4096) as u16
                }
                "--lighting" => {
                    launch.direct = match value()?.as_ref() {
                        "direct" => true,
                        "gi" => false,
                        _ => return Err(bad()),
                    }
                }
                _ => return Err(invalid(format!("unknown launch argument {key}"))),
            }
        }
        if survival {
            if launch.mode != Mode::Sandbox {
                return Err(invalid("--survival requires --singleplayer"));
            }
            launch.mode = Mode::Survival;
        }
        launch.capture = path.map(|path| Capture {
            path,
            frames,
            wait_for_world: launch.mode != Mode::Menu,
        });
        Ok(launch)
    }

    pub fn apply(&self, settings: &mut Settings) -> io::Result<()> {
        if let Some(fov) = self.fov {
            settings.set_fov(fov)?;
        }
        let active = settings.quality();
        if self.direct && active.gi {
            settings.customize(super::Quality {
                gi: false,
                ..active
            });
        }
        Ok(())
    }
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Paths {
    pub settings: PathBuf,
    pub column_design: PathBuf,
    pub save_override: Option<PathBuf>,
}

impl Paths {
    /// Use survival only for default paths and new worlds. The server reads existing world modes.
    pub fn world(&self, survival: bool) -> &Path {
        self.save_override.as_deref().unwrap_or_else(|| {
            Path::new(if survival {
                "save/survival/world3d.bin"
            } else {
                "save/world3d.bin"
            })
        })
    }
}

#[derive(Clone, Debug, PartialEq)]
pub struct Startup {
    pub launch: Launch,
    pub paths: Paths,
}

impl Startup {
    /// Resolve the default user data directory and certificate from the working directory.
    pub fn from_process() -> io::Result<Self> {
        let args = env::args_os()
            .skip(1)
            .map(|s| {
                s.into_string()
                    .map_err(|_| invalid("launch argument is not valid Unicode"))
            })
            .collect::<io::Result<Vec<_>>>()?;
        Self::resolve(args, &env::current_dir()?, None, |k| env::var_os(k))
    }

    /// Accept injected project and user data directories and environment. Derive missing directories only
    /// from the supplied environment. Explicit overrides take precedence.
    pub fn resolve(
        args: impl IntoIterator<Item = impl AsRef<str>>,
        project: &Path,
        userdata: Option<&Path>,
        read: impl Fn(&str) -> Option<OsString>,
    ) -> io::Result<Self> {
        let launch = Launch::parse(args, project)?;
        let userdata = userdata
            .map(Path::to_owned)
            .or_else(|| default_userdata(&read));
        // Only current EXA names are read. Rendering follows its single default path.
        let var = |key: &str| read(&format!("EXA_{key}"));
        let path = |key| var(key).filter(|p| !p.is_empty()).map(PathBuf::from);
        let user_file = |key, filename: &str| -> io::Result<PathBuf> {
            if let Some(p) = path(key) {
                return Ok(p);
            }
            let base = userdata
                .as_deref()
                .ok_or_else(|| invalid(format!("cannot locate user directory, set EXA_{key}")))?;
            Ok(base.join("exa").join(filename))
        };
        let paths = Paths {
            settings: user_file("SETTINGS_PATH", "settings.cfg")?,
            column_design: user_file("COLUMN_DESIGN_PATH", "column-design.json")?,
            save_override: path("SAVE_PATH"),
        };
        Ok(Self { launch, paths })
    }

    pub fn open_settings(&self) -> io::Result<SettingsFile> {
        let mut file = SettingsFile::open(&self.paths.settings)?;
        self.launch.apply(&mut file.values)?;
        Ok(file)
    }
}

fn default_userdata(read: impl Fn(&str) -> Option<OsString>) -> Option<PathBuf> {
    let dir = |k| read(k).map(PathBuf::from).filter(|p| p.is_absolute());
    let data = if cfg!(windows) {
        dir("APPDATA")?
    } else if cfg!(target_os = "macos") {
        dir("HOME")?.join("Library/Application Support")
    } else {
        dir("XDG_DATA_HOME").or_else(|| dir("HOME").map(|p| p.join(".local/share")))?
    };
    Some(data)
}
