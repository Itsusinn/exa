use super::{finite, invalid, Settings, SettingsFile};
use std::{
    env,
    ffi::OsString,
    fs, io,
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

/// 拍摄期间宿主使用虚拟输入。等待菜单或世界就绪、帧数达标且近区待办清空。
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
    /// 只传游戏参数，可带开头的 --。project 为原 res://.. 对应的项目目录。
    /// CERT_PATH 是独立服的输出配置；客户端只用 --cert 或项目默认路径。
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
                    .ok_or_else(|| invalid(format!("{key} 缺少参数值")))
            };
            let bad = || invalid(format!("{key} 的参数值无效"));
            match key {
                "--demo" | "--singleplayer" | "--connect" => {
                    let mode = match key {
                        "--demo" => Mode::Demo,
                        "--singleplayer" => Mode::Sandbox,
                        _ => Mode::Multiplayer,
                    };
                    if launch.mode != Mode::Menu && launch.mode != mode {
                        return Err(invalid("离线漫游、单人游戏和多人连接只能选择一种"));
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
                _ => return Err(invalid(format!("无法识别启动参数 {key}"))),
            }
        }
        if survival {
            if launch.mode != Mode::Sandbox {
                return Err(invalid("--survival 需与 --singleplayer 一起使用"));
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
pub struct Features {
    pub water: bool,
    pub vegetation: bool,
    pub v4: bool,
    pub v5: bool,
    pub v6: bool,
    pub v7: bool,
    pub v9: bool,
    pub v11: bool,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Paths {
    pub settings: PathBuf,
    pub column_design: PathBuf,
    pub save_override: Option<PathBuf>,
}

impl Paths {
    /// survival 仅用于选择默认路径及新建时的模式。旧世界模式由权威服读取。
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
    pub features: Features,
    pub paths: Paths,
}

impl Startup {
    /// Windows 对应 %APPDATA%/Godot/app_userdata。用当前工作目录解析默认证书。
    pub fn from_process() -> io::Result<Self> {
        let args = env::args_os()
            .skip(1)
            .map(|s| {
                s.into_string()
                    .map_err(|_| invalid("启动参数不是有效的 Unicode 文本"))
            })
            .collect::<io::Result<Vec<_>>>()?;
        Self::resolve(args, &env::current_dir()?, None, |k| env::var_os(k))
    }

    /// 可注入项目目录、Godot 的 app_userdata 目录和环境。未指定目录时只从
    /// 传入的环境推导，遇到显式覆盖不探测默认文件。仅读取文件元数据。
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
        // 新变量存在但为空时也遮住旧值。路径再回到默认，开关仅以 "0" 禁用。
        let var = |key: &str| read(&format!("EXA_{key}")).or_else(|| read(&format!("CDDA_{key}")));
        let enabled = |key| var(key).as_deref() != Some(std::ffi::OsStr::new("0"));
        let v6 = enabled("V6");
        let v7 = enabled("V7");
        let features = Features {
            water: enabled("WATER"),
            vegetation: enabled("VEGETATION"),
            v4: enabled("V4"),
            v5: enabled("V5"),
            v6,
            v7,
            v9: v7 && enabled("V9"),
            v11: v6 && enabled("V11"),
        };
        let path = |key| var(key).filter(|p| !p.is_empty()).map(PathBuf::from);
        let user_file = |key, filename: &str| {
            if let Some(p) = path(key) {
                return Ok(p);
            }
            let base = userdata
                .as_deref()
                .ok_or_else(|| invalid(format!("无法确定用户目录，请设置 EXA_{key}")))?;
            let current = base.join("exa").join(filename);
            let legacy = base.join("Dungeon 3D").join(filename);
            // 新路径是目录、链接或不可读时也不得绕过它另建设置。
            match fs::symlink_metadata(&current) {
                Err(e) if e.kind() == io::ErrorKind::NotFound => match fs::metadata(&legacy) {
                    Ok(m) if m.is_file() => return Ok(legacy),
                    Err(e) if e.kind() != io::ErrorKind::NotFound => return Err(e),
                    _ => {}
                },
                Err(e) => return Err(e),
                Ok(_) => {}
            }
            Ok(current)
        };
        let paths = Paths {
            settings: user_file("SETTINGS_PATH", "settings.cfg")?,
            column_design: user_file("COLUMN_DESIGN_PATH", "column-design.json")?,
            save_override: path("SAVE_PATH"),
        };
        Ok(Self {
            launch,
            features,
            paths,
        })
    }

    pub fn open_settings(&self) -> io::Result<SettingsFile> {
        let mut file = SettingsFile::open(&self.paths.settings, &self.features)?;
        self.launch.apply(&mut file.values)?;
        Ok(file)
    }
}

fn default_userdata(read: impl Fn(&str) -> Option<OsString>) -> Option<PathBuf> {
    let dir = |k| read(k).map(PathBuf::from).filter(|p| p.is_absolute());
    let data = if cfg!(windows) {
        dir("APPDATA")?.join("Godot")
    } else if cfg!(target_os = "macos") {
        dir("HOME")?.join("Library/Application Support/Godot")
    } else {
        dir("XDG_DATA_HOME")
            .or_else(|| dir("HOME").map(|p| p.join(".local/share")))?
            .join("godot")
    };
    Some(data.join("app_userdata"))
}
