//! Build only under window-check. Route virtual events through Controls without touching system input queues.
pub(crate) mod drops;
pub(crate) mod fixture;
pub(crate) mod horizon;
pub(crate) mod industry;
pub(crate) mod menu;
pub(crate) mod world;

use crate::{
    controls::{Controls, SystemPointer},
    gpu::{Presented, Shot},
    isolation,
};
use anyhow::{ensure, Context, Result};
use exa_native_client::{
    input::{Button, Capture, Edge, Event, Key, Mode},
    settings::Startup,
    Flow,
};
use serde_json::json;
use std::{
    env,
    fs::{self, File},
    io::Write,
    path::{Path, PathBuf},
    time::{Duration, Instant},
};
use winit::{dpi::PhysicalSize, window::Window};

const RESIZED: [u32; 2] = [961, 601];

#[derive(Debug)]
enum Stage {
    First,
    Moving([f32; 3]),
    Released([f32; 3], Instant),
    Resizing,
    Exit,
}

pub struct Check {
    out: PathBuf,
    events: File,
    start: Instant,
    pub deadline: Instant,
    stage: Stage,
    menu: Option<menu::Driver>,
    world: Option<world::Driver>,
    industry: Option<industry::Driver>,
    drops: Option<drops::Driver>,
    horizon: Option<horizon::Driver>,
}

#[derive(Debug, Clone, Copy, PartialEq)]
enum Profile {
    Demo,
    Menu,
    World,
    Industry,
    Drops,
    Horizon,
}

const PROFILES: [(&str, Profile); 5] = [
    ("EXA_R10_NATIVE_MENU", Profile::Menu),
    ("EXA_R10_NATIVE_WORLD", Profile::World),
    ("EXA_R10_NATIVE_INDUSTRY", Profile::Industry),
    ("EXA_R10_NATIVE_DROPS", Profile::Drops),
    ("EXA_R10_NATIVE_HORIZON", Profile::Horizon),
];

fn launch_profile(
    mut lookup: impl FnMut(&str) -> Option<std::ffi::OsString>,
    args: &[std::ffi::OsString],
) -> Result<Profile> {
    let mut selected = None;
    for (key, mode) in PROFILES {
        if let Some(value) = lookup(key) {
            ensure!(
                value == "1" && selected.is_none() && args.is_empty(),
                "Invalid or conflicting window check"
            );
            selected = Some(mode);
        }
    }
    match (selected, args) {
        (Some(mode), []) => Ok(mode),
        (None, [arg]) if arg == "--demo" => Ok(Profile::Demo),
        _ => anyhow::bail!("Select exactly one window check"),
    }
}

#[test]
fn exclusive_profiles() {
    let demo = ["--demo".into()];
    assert_eq!(launch_profile(|_| None, &demo).unwrap(), Profile::Demo);
    assert!(launch_profile(|_| None, &[]).is_err());
    assert!(launch_profile(|_| None, &["--connect".into()]).is_err());
    for (key, mode) in PROFILES {
        let only = |k: &str| (k == key).then(|| "1".into());
        assert_eq!(launch_profile(only, &[]).unwrap(), mode);
        assert!(launch_profile(only, &demo).is_err());
        for (other, _) in PROFILES {
            assert!(launch_profile(
                |k| if k == other {
                    Some(if key == other { "0" } else { "1" }.into())
                } else {
                    only(k)
                },
                &[]
            )
            .is_err());
        }
    }
}

impl Check {
    pub fn open(start: Instant) -> Result<Self> {
        let path = env::var_os("EXA_R10_WINDOW_CHECK")
            .context("Dedicated check output directory required")?;
        let desktop = isolation::verify()?;
        let mode = launch_profile(
            |k| env::var_os(k),
            &env::args_os().skip(1).collect::<Vec<_>>(),
        )?;
        crate::mcp::authorize(match mode {
            Profile::Demo => "window",
            Profile::Menu => "menu",
            Profile::World => "world",
            Profile::Industry => "industry",
            Profile::Drops => "drops",
            Profile::Horizon => "horizon",
        })?;
        let horizon = (mode == Profile::Horizon)
            .then(|| horizon::Driver::open(Path::new(&path)))
            .transpose()?;
        let world = (mode == Profile::World)
            .then(|| world::Driver::open(Path::new(&path)))
            .transpose()?;
        let industry = (mode == Profile::Industry)
            .then(|| industry::Driver::open(Path::new(&path)))
            .transpose()?;
        let drops = (mode == Profile::Drops)
            .then(|| drops::Driver::open(Path::new(&path)))
            .transpose()?;
        let out = fresh_output(Path::new(&path))?;
        let menu = (mode == Profile::Menu)
            .then(|| menu::Driver::open(&out))
            .transpose()?;
        let events = File::create_new(out.join("events.jsonl"))?;
        let seconds = match mode {
            Profile::Industry | Profile::Horizon => 210,
            _ => 90,
        };
        let mut check = Self {
            out,
            events,
            start,
            deadline: start + Duration::from_secs(seconds),
            stage: Stage::First,
            menu,
            world,
            industry,
            drops,
            horizon,
        };
        check.log(json!({"desktop":desktop,"pid":std::process::id(),"input":"virtual"}))?;
        Ok(check)
    }

    pub fn startup(&self) -> Result<Startup> {
        if let Some(h) = &self.horizon {
            return Ok(h.startup.clone());
        }
        if let Some(driver) = &self.drops {
            return Ok(driver.files.startup.clone());
        }
        if let Some(driver) = &self.industry {
            return Ok(driver.startup.clone());
        }
        if let Some(world) = &self.world {
            return Ok(world.startup.clone());
        }
        if let Some(menu) = &self.menu {
            return Ok(menu.startup());
        }
        Ok(Startup::resolve(
            ["--demo"],
            &self.out,
            Some(&self.out),
            |key| (key == "EXA_SAVE_PATH").then(|| self.out.join("world.bin").into_os_string()),
        )?)
    }

    pub fn is_menu(&self) -> bool {
        self.menu.is_some()
    }

    pub fn configure(&self, game: &mut exa_native_client::Controller) -> Result<()> {
        if let Some(driver) = &self.drops {
            ensure!(game.set_identity_path(driver.files.identity.clone()));
        } else if self.is_menu() || self.is_world() {
            let user = self
                .out
                .parent()
                .context("Missing run directory")?
                .join("user");
            ensure!(game.set_identity_path(user.join("client.uuid")));
        }
        Ok(())
    }

    pub fn adapter(&mut self, info: wgpu::AdapterInfo) -> Result<()> {
        self.log(json!({"adapter":info.name,"backend":format!("{:?}",info.backend),
            "kind":format!("{:?}",info.device_type),"driver":info.driver,"driver_info":info.driver_info}))?;
        ensure!(
            matches!(
                info.device_type,
                wgpu::DeviceType::DiscreteGpu | wgpu::DeviceType::IntegratedGpu
            ) && info.backend == wgpu::Backend::Vulkan,
            "Vulkan hardware required"
        );
        if let Ok(expected) = env::var("EXA_R10_ADAPTER") {
            ensure!(
                expected == info.name,
                "Graphics adapter differs from the requested device"
            );
        }
        Ok(())
    }

    pub fn log(&mut self, value: serde_json::Value) -> Result<()> {
        self.log_at_present(value).map(|_| ())
    }

    fn log_at_present(&mut self, value: serde_json::Value) -> Result<u128> {
        let us = self.start.elapsed().as_micros();
        let row = json!({"us":us,"data":value}).to_string();
        if let Some(h) = &mut self.horizon {
            h.account(row.len())?;
        }
        if let Some(world) = &mut self.world {
            world.account(row.len())?;
        }
        if let Some(driver) = &mut self.industry {
            driver.account(row.len())?;
        }
        if let Some(driver) = &mut self.drops {
            driver.bytes += row.len() + 1;
            ensure!(row.len() <= 8192 && driver.bytes <= 64 * 1024 * 1024);
        }
        writeln!(self.events, "{row}")?;
        Ok(us)
    }

    pub fn shot(&self, size: [u32; 2]) -> Option<Shot> {
        let name = match &self.menu {
            Some(menu) => menu.shot(size)?,
            None if self.horizon.is_some() => self.horizon.as_ref()?.shot?,
            None if self.drops.is_some() => self.drops.as_ref()?.shot()?,
            None if self.industry.is_some() => self.industry.as_ref()?.shot()?,
            None if self.is_world() => self.world.as_ref()?.shot()?,
            None => match self.stage {
                Stage::First => "before.png",
                Stage::Resizing if size == RESIZED => "after.png",
                _ => return None,
            },
        };
        Some(Shot {
            path: self.out.join(name),
            deadline: self.deadline,
        })
    }

    pub fn presented(
        &mut self,
        window: &Window,
        controls: &mut Controls,
        frame: &Presented,
        count: u64,
    ) -> Result<bool> {
        ensure!(controls.mode == Mode::Virtual && controls.game.frame().demo);
        let pointer = SystemPointer(window);
        let position = controls.game.frame().world.body.position;
        let camera = controls.game.camera().context("Offline camera not ready")?;
        self.log(
            json!({"present":count,"size":frame.size,"dpi":window.scale_factor(),
            "readback":frame.saved,"solid":frame.solid,"near":frame.scene.current,
            "pending":frame.scene.pending,"columns":frame.scene.columns,
            "body":position,"eye":camera.eye,"yaw":camera.view.yaw,"pitch":camera.view.pitch,
            "capture":format!("{:?}",controls.game.capture()),"stage":format!("{:?}",self.stage)}),
        )?;
        if frame.saved {
            ensure!(frame.scene.ready(true) && frame.solid > 0);
            ensure!(window.inner_size() == PhysicalSize::new(frame.size[0], frame.size[1]));
        }
        match self.stage {
            Stage::First if frame.saved => {
                ensure!(frame.size == [1280, 800] && controls.game.capture() == Capture::Free);
                controls.focus(true, &pointer);
                click(controls, &pointer)?;
                controls.send(Event::Motion { dx: 96., dy: 12. }, false, &pointer);
                let view = controls
                    .game
                    .camera()
                    .context("Camera missing after turn")?
                    .view;
                ensure!(view.yaw != camera.view.yaw && view.pitch != camera.view.pitch);
                controls.send(
                    Event::Key {
                        physical: Key::W,
                        logical: Key::W,
                        edge: Edge::Press,
                        modifiers: Default::default(),
                    },
                    false,
                    &pointer,
                );
                self.log(
                    json!({"virtual":"focus-left-motion-W","first_click_dispatch":false,
                    "from":position,"yaw":view.yaw,"pitch":view.pitch}),
                )?;
                self.stage = Stage::Moving(position);
            }
            Stage::Moving(from) if horizontal(from, position) > 0.2 => {
                controls.focus(false, &pointer);
                ensure!(controls.game.capture() == Capture::Free);
                controls.focus(true, &pointer);
                ensure!(controls.game.capture() == Capture::Free);
                // Omit W release. Remaining stationary after recapture verifies that held keys were cleared.
                click(controls, &pointer)?;
                self.log(json!({"virtual":"blur-focus-left","restored_free":true,"at":position}))?;
                self.stage = Stage::Released(position, Instant::now());
            }
            Stage::Released(at, since) => {
                ensure!(
                    horizontal(at, position) < 1e-5,
                    "Reacquiring capture resumed movement from before focus loss"
                );
                if since.elapsed() >= Duration::from_millis(180) {
                    let effect = controls.game.release();
                    controls.apply(effect, &pointer);
                    let _ = window.request_inner_size(PhysicalSize::new(RESIZED[0], RESIZED[1]));
                    self.log(
                        json!({"stationary_ms":since.elapsed().as_millis(),"request_size":RESIZED}),
                    )?;
                    self.stage = Stage::Resizing;
                }
            }
            Stage::Resizing if frame.saved => {
                ensure!(frame.size == RESIZED);
                self.stage = Stage::Exit;
                return Ok(true);
            }
            _ => {}
        }
        Ok(false)
    }

    pub fn finish(&mut self, controls: &Controls, count: u64) -> Result<()> {
        let f = controls.game.frame();
        ensure!(
            (self.is_menu() || self.is_world() || matches!(self.stage, Stage::Exit))
                && f.flow == Flow::Exited
                && !f.shutdown_pending
                && !f.local_running
                && controls.game.capture() == Capture::Free
        );
        ensure!(Instant::now() < self.deadline);
        let desktop = isolation::verify()?;
        let mut report = json!({"passed":true,"desktop":desktop,"controller":"Exited",
            "presented":count,"readbacks":["before.png","after.png"],"system_input":false,
            "scanout_verified":false,"elapsed_ms":self.start.elapsed().as_millis()});
        if let Some(menu) = &self.menu {
            menu.report(controls, &self.out, &mut report)?;
        }
        self.world_report(controls, &mut report)?;
        if let Some(h) = &mut self.horizon {
            h.report(controls, &mut report)?;
        }
        if let Some(driver) = &mut self.industry {
            driver.report(controls, &mut report)?;
        }
        if let Some(driver) = &self.drops {
            driver.report(&mut report)?;
        }
        self.log(report.clone())?;
        serde_json::to_writer_pretty(File::create_new(self.out.join("result.json"))?, &report)?;
        Ok(())
    }
}

fn horizontal(a: [f32; 3], b: [f32; 3]) -> f32 {
    (a[0] - b[0]).hypot(a[2] - b[2])
}

fn fresh_output(path: &Path) -> Result<PathBuf> {
    let repo = Path::new(env!("CARGO_MANIFEST_DIR"))
        .join("../..")
        .canonicalize()?;
    let target = repo.join("target");
    ensure!(
        target.canonicalize()? == target,
        "Redirected target directory rejected"
    );
    ensure!(path.is_absolute(), "Check directory must be absolute");
    let parent = path
        .parent()
        .context("Missing output parent")?
        .canonicalize()?;
    ensure!(
        parent.starts_with(&target),
        "Check output must be under this worktree's target directory"
    );
    let out = parent.join(path.file_name().context("Missing new directory name")?);
    fs::create_dir(&out)?;
    ensure!(out.canonicalize()? == out);
    Ok(out)
}

#[test]
fn output_must_be_new_and_under_this_target() {
    use std::time::{SystemTime, UNIX_EPOCH};
    let repo = Path::new(env!("CARGO_MANIFEST_DIR"))
        .parent()
        .unwrap()
        .parent()
        .unwrap();
    let stamp = SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .unwrap()
        .as_nanos();
    let out = repo
        .join("target")
        .join(format!("m3d1-check-{}-{stamp}", std::process::id()));
    assert!(fresh_output(Path::new("relative")).is_err());
    assert!(fresh_output(&repo.join("crates/native-desktop")).is_err());
    assert!(fresh_output(&out).is_ok());
    assert!(fresh_output(&out).is_err());
}

fn click(controls: &mut Controls, pointer: &SystemPointer<'_>) -> Result<()> {
    ensure!(!controls.send(Event::Button(Button::Left, Edge::Press), false, pointer));
    controls.send(Event::Button(Button::Left, Edge::Release), true, pointer);
    ensure!(controls.game.capture() == Capture::Captured);
    Ok(())
}
