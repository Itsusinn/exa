use super::{finite, invalid, Settings, SettingsFile};
use clap::Parser;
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

#[derive(Parser)]
#[command(
    name = "exa",
    no_binary_name = true,
    args_override_self = true,
    disable_help_flag = true
)]
struct LaunchArgs {
    #[arg(long, group = "mode")]
    demo: bool,
    #[arg(long, group = "mode")]
    singleplayer: bool,
    #[arg(long, group = "mode")]
    connect: bool,
    #[arg(long, requires = "singleplayer")]
    survival: bool,
    #[arg(long, default_value = "127.0.0.1:9876", allow_hyphen_values = true, value_parser = text)]
    server: String,
    #[arg(long, default_value = "Explorer", allow_hyphen_values = true, value_parser = text)]
    name: String,
    #[arg(long, allow_hyphen_values = true, value_parser = text)]
    cert: Option<String>,
    #[arg(long, allow_hyphen_values = true, value_parser = angle)]
    fov: Option<f64>,
    #[arg(long, allow_hyphen_values = true, value_parser = angle, default_value_t = 0.0)]
    yaw: f64,
    #[arg(long, allow_hyphen_values = true, value_parser = text)]
    capture: Option<String>,
    #[arg(long, allow_negative_numbers = true, default_value_t = 64)]
    capture_frames: i64,
    #[arg(long, value_parser = ["direct", "gi"], default_value = "gi")]
    lighting: String,
}

fn text(value: &str) -> io::Result<String> {
    if value.starts_with("--") || value.trim().is_empty() {
        return Err(invalid("expected a non-empty argument value"));
    }
    Ok(value.to_owned())
}

fn angle(value: &str) -> io::Result<f64> {
    finite(
        value.parse().map_err(|_| invalid("invalid angle"))?,
        "angle",
    )
}

impl Launch {
    /// Pass only game arguments with an optional leading --.
    /// CERT_PATH configures dedicated server output. The client uses --cert or its project default.
    pub fn parse(
        args: impl IntoIterator<Item = impl AsRef<str>>,
        project: &Path,
    ) -> io::Result<Self> {
        let mut args = args.into_iter().peekable();
        args.next_if(|s| s.as_ref() == "--");
        // The launch interface accepts separate values and only one leading separator.
        let args: Vec<_> = args.map(|s| s.as_ref().to_owned()).collect();
        if args
            .iter()
            .any(|s| s == "--" || (s.starts_with("--") && s.contains('=')))
        {
            return Err(invalid("expected separate launch options and values"));
        }
        let args = LaunchArgs::try_parse_from(args).map_err(|err| invalid(err.to_string()))?;
        let mode = if args.survival {
            Mode::Survival
        } else if args.singleplayer {
            Mode::Sandbox
        } else if args.demo {
            Mode::Demo
        } else if args.connect {
            Mode::Multiplayer
        } else {
            Mode::Menu
        };
        Ok(Self {
            mode,
            server: args.server,
            name: args.name,
            certificate: args
                .cert
                .map_or_else(|| project.join("save/server.cert.der"), PathBuf::from),
            yaw_radians: args.yaw.to_radians(),
            capture: args.capture.map(|path| Capture {
                path: path.into(),
                frames: args.capture_frames.clamp(1, 4096) as u16,
                wait_for_world: mode != Mode::Menu,
            }),
            fov: args.fov,
            direct: args.lighting == "direct",
        })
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
        let userdata = exa_client_session::identity::user_data_dir();
        Self::resolve(args, &env::current_dir()?, userdata.as_deref(), |k| {
            env::var_os(k)
        })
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
