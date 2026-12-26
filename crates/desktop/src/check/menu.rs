//! No-argument menu validation under window-check. Share offline window and readback handling.
pub(crate) mod input;
mod route;
#[cfg(test)]
mod tests;

use super::{isolation, Check, Controls, Presented, Startup, Window, RESIZED};
use crate::{keys::Keys, ui::Overlay};
use anyhow::{ensure, Context, Result};
use exa_client_runtime::{
    input::{Capture, Mode},
    settings::UiScale,
    Flow,
};
use input::NoPointer;
pub(crate) use route::Layout;
use route::{Route, Stage, SHOTS};
use serde_json::{json, Value};
use std::{
    env, fs,
    path::{Path, PathBuf},
};
use winit::dpi::PhysicalSize;

const PROFILE: &str = "exa-native-menu-v1";

pub(super) struct Driver {
    startup: Startup,
    route: Route,
    keys: Keys,
}

pub(super) fn run_id(run: &Path) -> Result<()> {
    let id = run
        .file_name()
        .and_then(|name| name.to_str())
        .and_then(|name| name.strip_prefix("r10-native-"))
        .context("Current check directory required")?;
    ensure!(id.len() == 32 && id.bytes().all(|b| matches!(b, b'0'..=b'9' | b'a'..=b'f')));
    Ok(())
}

pub(super) fn startup(user: &Path) -> Result<Startup> {
    let mut launch = Startup::resolve([] as [&str; 0], user, Some(user), |key| {
        let file = match key {
            "EXA_SETTINGS_PATH" => "settings.cfg",
            "EXA_COLUMN_DESIGN_PATH" => "column-design.json",
            "EXA_SAVE_PATH" => "world3d.bin",
            _ => return None,
        };
        Some(user.join(file).into_os_string())
    })?;
    launch.launch.certificate = user.join("cert.der");
    Ok(launch)
}

fn verify(out: &Path) -> Result<()> {
    verify_paths(out, "EXA_R10_NATIVE_MENU")
}

pub(super) fn verify_paths(out: &Path, flag: &str) -> Result<()> {
    isolation::verify()?;
    let run = out.parent().context("Missing run directory")?;
    run_id(run)?;
    let repo = Path::new(env!("CARGO_MANIFEST_DIR"))
        .join("../..")
        .canonicalize()?;
    let user = run.join("user");
    ensure!(run.parent() == Some(repo.join("target").as_path()) && out == run.join("out"));
    ensure!(out.canonicalize()? == out && user.canonicalize()? == user && user.is_dir());
    let same = |key: &str, expected: &Path| -> Result<()> {
        let path = PathBuf::from(env::var_os(key).context("Missing isolation variable")?);
        ensure!(path.is_absolute() && path.file_name() == expected.file_name());
        ensure!(
            path.parent()
                .context("Missing parent directory")?
                .canonicalize()?
                == expected.parent().unwrap()
        );
        Ok(())
    };
    same("EXA_R10_WINDOW_CHECK", out)?;
    for key in [
        "HOME",
        "USERPROFILE",
        "APPDATA",
        "LOCALAPPDATA",
        "TEMP",
        "TMP",
    ] {
        same(key, &user)?;
    }
    for (key, file) in [
        ("EXA_SETTINGS_PATH", "settings.cfg"),
        ("EXA_IDENTITY_PATH", "client.uuid"),
        ("EXA_CERT_PATH", "cert.der"),
        ("EXA_SAVE_PATH", "world3d.bin"),
        ("EXA_COLUMN_DESIGN_PATH", "column-design.json"),
    ] {
        same(key, &user.join(file))?;
        if file != "settings.cfg" {
            ensure!(
                !user.join(file).try_exists()?,
                "Unexpected access to world or identity files"
            );
        }
    }
    ensure!(env::var(flag)? == "1");
    ensure!(!env::var("EXA_R10_ADAPTER")?.is_empty());
    Ok(())
}

fn offline(c: &Controls) -> Result<()> {
    let frame = c.game.frame();
    ensure!(c.mode == Mode::Virtual && c.game.capture() == Capture::Free);
    ensure!(matches!(frame.flow, Flow::Home | Flow::Exited));
    ensure!(!frame.demo && !frame.connected && !frame.local_running && !frame.shutdown_pending);
    Ok(())
}

impl Driver {
    pub fn open(out: &Path) -> Result<Self> {
        verify(out)?;
        let user = out.parent().unwrap().join("user");
        ensure!(
            fs::read_dir(&user)?.next().is_none(),
            "Fresh user directory required"
        );
        Ok(Self {
            startup: startup(&user)?,
            route: Route::default(),
            keys: Keys::default(),
        })
    }

    pub fn startup(&self) -> Startup {
        self.startup.clone()
    }

    pub fn shot(&self, size: [u32; 2]) -> Option<&'static str> {
        self.route.shot(size)
    }

    fn saved(&self, c: &Controls) -> Result<()> {
        ensure!(c.ui.file.values.scale == UiScale::Percent100);
        ensure!(self.startup.open_settings()?.values == c.ui.file.values);
        Ok(())
    }

    pub fn report(&self, c: &Controls, out: &Path, report: &mut Value) -> Result<()> {
        verify(out)?;
        offline(c)?;
        ensure!(self.route.stage == Stage::Done && c.game.frame().flow == Flow::Exited);
        self.saved(c)?;
        report["profile"] = json!(PROFILE);
        report["readbacks"] = json!(SHOTS);
        report["scale_percent"] = json!(c.ui.file.values.scale as u8);
        report["connected"] = json!(c.game.frame().connected);
        report["local_running"] = json!(c.game.frame().local_running);
        Ok(())
    }
}

impl Check {
    /// Call after successful presentation and optional readback. Check actions, dispatch normally and schedule the next input.
    pub fn menu_presented(
        &mut self,
        window: &Window,
        c: &mut Controls,
        frame: &Presented,
        ui: Overlay,
        count: u64,
    ) -> Result<bool> {
        verify(&self.out)?;
        offline(c)?;
        ensure!(ui.menu_drawn && frame.flow == Flow::Home && frame.solid == 0);
        ensure!(window.inner_size() == PhysicalSize::new(frame.size[0], frame.size[1]));
        let driver = self.menu.as_ref().context("Missing menu driver")?;
        let stage = driver.route.stage;
        let action = driver
            .route
            .action(ui.output.action.as_ref(), &c.ui.file.values)?;
        let file = driver.shot(frame.size);
        let ppp = ui.output.full.pixels_per_point;
        let closing = c.finish_ui(ui.output, ui.menu_drawn, None, &NoPointer);
        offline(c)?;
        ensure!(closing == (stage == Stage::Exiting));
        if stage == Stage::Saving {
            driver.saved(c)?;
        }
        let layout = ui.layout;
        let dpi = window.scale_factor();
        let seconds = frame.landscape_seconds.context("Missing valley draw")?;
        let f = c.game.frame();
        let menu = &c.ui.menu;
        self.log(json!({
            "present":count,"size":frame.size,"dpi":dpi,"ppp":ppp,"seconds":seconds,
            "stage":format!("{stage:?}"),"readback":frame.saved,"png":file,
            "page":format!("{:?}",ui.page),"focus":ui.focus,"scale_percent":ui.scale as u8,
            "action":action,"after_page":format!("{:?}",menu.panel()),
            "after_focus":menu.focused_label(),"after_scale_percent":c.ui.file.values.scale as u8,
            "preedit":layout.preedit,"committed":layout.committed,"percent":layout.percent,
            "home_labels":layout.home_labels,"focused":c.focused,"flow":format!("{:?}",f.flow),
            "capture":format!("{:?}",c.game.capture()),"connected":f.connected,
            "local_running":f.local_running,"shutdown_pending":f.shutdown_pending,
            "solid":frame.solid,"near":frame.scene.current,"pending":frame.scene.pending,
            "columns":frame.scene.columns
        }))?;
        let driver = self.menu.as_mut().unwrap();
        if let Some(input) = driver.route.advance(
            frame.size,
            seconds,
            menu.panel(),
            menu.focused_label(),
            &layout,
            frame.saved,
        )? {
            verify(&self.out)?;
            let mut row = input.send(c, &mut driver.keys, dpi, || {
                let _ = window.request_inner_size(PhysicalSize::new(RESIZED[0], RESIZED[1]));
            })?;
            row["after_present"] = json!(count);
            self.log(row)?;
        }
        Ok(closing)
    }
}
