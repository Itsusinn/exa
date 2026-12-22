//! Apply preferences after presentation, then observe the pipelines of the next world pass.
use super::{
    menu::{
        self,
        input::{stroke, NoPointer},
    },
    Check, Controls, Presented, Stage, Startup, Window,
};
use crate::ui::Overlay;
use anyhow::{ensure, Context, Result};
use exa_native_client::{
    input::{Capture, Edge, Event, Key, Mode, Panel},
    Flow,
};
use exa_native_ui::Action;
use serde_json::{json, Value};
use std::{
    fs::{self, File},
    io::Write,
    path::Path,
};
use winit::{
    dpi::PhysicalSize,
    keyboard::{Key as Logical, ModifiersState, NamedKey},
};

const LEGACY: &str = "[video]\nantialiasing=\"taa\"\ngi=false\nfov=83\n[other]\nkeep=17\n";
const FLAG: &str = "EXA_R10_NATIVE_QUALITY";
const SHOTS: [(usize, &str); 11] = [
    (0, "legacy.png"),
    (44, "custom.png"),
    (85, "low.png"),
    (126, "medium.png"),
    (167, "high.png"),
    (208, "ultra.png"),
    (249, "restored.png"),
    (293, "bounce.png"),
    (335, "off.png"),
    (376, "taa.png"),
    (419, "resume.png"),
];

pub(super) struct Driver {
    pub startup: Startup,
    warm: usize,
    step: Option<usize>,
}

fn input(step: usize) -> Option<NamedKey> {
    use NamedKey::*;
    Some(match step {
        0 | 376 | 378 => Escape,
        1 => ArrowDown,
        2 => Enter,
        4 | 5 | 249..=251 | 293 => Tab,
        44 | 85 | 126 | 167 | 208 | 252 | 294 => ArrowRight,
        335 => ArrowLeft,
        _ => return None,
    })
}

pub(crate) fn changed(step: usize) -> bool {
    step.checked_sub(1)
        .and_then(input)
        .is_some_and(|k| matches!(k, NamedKey::ArrowRight | NamedKey::ArrowLeft))
}

pub(crate) fn send(c: &mut Controls, step: usize) -> Result<()> {
    if step == 0 {
        for edge in [Edge::Press, Edge::Release] {
            c.send(
                Event::Key {
                    logical: Key::Escape,
                    physical: Key::Escape,
                    edge,
                    modifiers: Default::default(),
                },
                false,
                &NoPointer,
            );
        }
        ensure!(c.ui.menu.panel() == Panel::Pause);
    } else if let Some(key) = input(step) {
        stroke(c, Logical::Named(key), None, ModifiersState::empty());
    }
    Ok(())
}

impl Driver {
    pub fn open(out: &Path) -> Result<Self> {
        menu::verify_paths(out, FLAG)?;
        let user = out.parent().unwrap().join("user");
        ensure!(fs::read_dir(&user)?.next().is_none());
        let startup = Startup::resolve(["--demo"], &user, Some(&user), |k| {
            (k == "EXA_SETTINGS_PATH").then(|| user.join("settings.cfg").into_os_string())
        })?;
        ensure!(startup.paths.settings == user.join("settings.cfg"));
        File::create_new(&startup.paths.settings)?.write_all(LEGACY.as_bytes())?;
        Ok(Self {
            startup,
            warm: 0,
            step: None,
        })
    }
    pub fn shot(&self) -> Option<&'static str> {
        SHOTS
            .iter()
            .find(|(n, _)| Some(*n) == self.step)
            .map(|x| x.1)
    }
    pub fn report(&self, out: &Path, c: &Controls, report: &mut Value) -> Result<()> {
        menu::verify_paths(out, FLAG)?;
        ensure!(self.step == Some(420) && self.startup.open_settings()?.values == c.ui.file.values);
        report["profile"] = json!("exa-native-quality-v1");
        report["readbacks"] = json!(SHOTS.map(|x| x.1));
        Ok(())
    }
}

impl Check {
    pub fn is_quality(&self) -> bool {
        self.quality.is_some()
    }
    pub fn quality_presented(
        &mut self,
        w: &Window,
        c: &mut Controls,
        f: &Presented,
        ui: Overlay,
        count: u64,
    ) -> Result<bool> {
        let d = self.quality.as_mut().context("Missing quality driver")?;
        let world = c.game.frame();
        ensure!(
            c.mode == Mode::Virtual
                && c.game.capture() == Capture::Free
                && world.demo
                && world.flow == Flow::World
                && !world.connected
                && !world.local_running
                && !world.shutdown_pending
        );
        ensure!(ui.request.is_none() && !ui.menu_drawn && f.flow == Flow::World);
        ensure!(
            count <= 4096
                && f.size == [1280, 800]
                && w.inner_size() == PhysicalSize::new(1280, 800)
        );
        let draws = ui.quality.context("Missing world encoding")?;
        let png = d.shot();
        ensure!(png.is_some() == f.saved && f.saved == f.rgba_sha256.is_some());
        let q = c.ui.file.values.quality();
        let preset = c.ui.file.values.preset();
        let action = matches!(ui.output.action, Some(Action::Settings(_)));
        ensure!(
            action == d.step.is_some_and(changed) && (action || ui.output.action.is_none()),
            "Unexpected settings action at {:?}",
            d.step
        );
        ensure!(!c.finish_ui(ui.output, false, Some(w), &NoPointer));
        if action {
            ensure!(d.startup.open_settings()?.values == c.ui.file.values);
        } else {
            ensure!(q == c.ui.file.values.quality() && preset == c.ui.file.values.preset());
        }
        let step = d.step;
        let mut key = None;
        let ready = f.scene.ready(true) && draws.solid > 0 && draws.photo > 0;
        if let Some(i) = step {
            ensure!(ready && c.focused && i <= 419);
            if i == 44 {
                ensure!(fs::read(&d.startup.paths.settings)? == LEGACY.as_bytes());
            }
            key = input(i).map(|k| format!("{k:?}"));
            send(c, i)?;
            d.step = Some(i + 1);
        } else {
            if count == 1 {
                c.focus(true, &NoPointer);
                key = Some("Focus".into());
            }
            d.warm = if ready { d.warm + 1 } else { 0 };
            if d.warm == 12 {
                d.step = Some(0);
            }
        }
        let s = &draws.shadows;
        let gi = draws.indirect;
        let pipeline = json!({"samples":draws.samples,"fxaa":draws.fxaa_resolved,"taa":draws.taa_resolved,
           "history":draws.temporal_history,"layers":s.layers,"resolution":s.resolution,"casters":s.terrain,
           "contacts":draws.screen_contacts,"reflections":draws.screen_reflections,"frame":gi.frame,"active":gi.active,
           "uploads":gi.uploads,"blend":gi.blend});
        self.log(
            json!({"present":count,"step":step,"size":f.size,"solid":f.solid,"photo":draws.photo,
            "near":f.scene.current,"pending":f.scene.pending,"columns":f.scene.columns,
            "page":format!("{:?}",ui.page),"focus":match ui.focus {
                Some("画质")=>"Preset",Some("全局光照")=>"GI",Some("抗锯齿")=>"AA",
                Some("设置")=>"Settings",Some("继续游戏")=>"Continue",Some("阴影")=>"Shadow",
                Some("雨雪粒子")=>"Particles",Some("界面缩放")=>"Scale",Some("全屏显示")=>"Fullscreen",
                None=>"None",_=>"Other"
            },"apply":action,"input":key,
            "preset":format!("{preset:?}"),"aa":format!("{:?}",q.antialiasing),"gi":q.gi,
            "particles":format!("{:?}",q.particles),"shadow":format!("{:?}",q.shadow),
            "pipeline":pipeline,"png":png,"rgba_sha256":f.rgba_sha256}),
        )?;
        if step == Some(419) {
            self.stage = Stage::Exit;
            return Ok(true);
        }
        Ok(false)
    }
}
