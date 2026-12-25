//! CPU layout and negative cases only. Intercept the first survival launch before dispatch.
use super::*;
use crate::ui::Status;
use exa_desktop::Scene;
use exa_native_client::{input::Capture, settings::Mode as Launch, Controller};
use exa_native_ui::{egui, Action, Output};
use std::{
    fs,
    path::PathBuf,
    time::{SystemTime, UNIX_EPOCH},
};

pub(super) fn user() -> PathBuf {
    let stamp = SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .unwrap()
        .as_nanos();
    let dir = Path::new(env!("CARGO_MANIFEST_DIR"))
        .join("../../target")
        .join(format!("m6b2-layout-{}-{stamp}", std::process::id()));
    fs::create_dir(&dir).unwrap();
    dir
}

fn presented(flow: Flow) -> Presented {
    Presented {
        size: [1280, 800],
        flow,
        saved: false,
        solid: 0,
        scene: Scene::default(),
        landscape_seconds: None,
        rgba_sha256: None,
    }
}

#[test]
fn click_production_menu_but_stop_before_any_launch() -> Result<()> {
    for dpi in [1., 1.25] {
        let user = user();
        let start = menu::startup(&user)?;
        ensure!(start.paths.world(true) == user.join("world3d.bin"));
        let (mut game, file) = Controller::open(&start, Mode::Virtual)?;
        ensure!(game.set_identity_path(user.join("client.uuid")));
        let mut ui = Status::new(&start, file, Mode::Virtual);
        ui.install_for_layout_test();
        let mut c = Controls::new(game, Mode::Virtual, ui);
        let mut keys = Keys::default();
        let mut route = Route::default();
        let frame = presented(Flow::Home);
        let mut clicks = vec![];
        for _ in 0..24 {
            let before = c.ui.check_panel();
            ensure!(c.ui.menu.visible() && c.game.frame().flow == Flow::Home);
            let mut output = c.ui.run(&c.game.frame(), frame.size, dpi);
            output.full.textures_delta.clear();
            let layout = Layout::inspect(&output, before, false, true, 0);
            let action = route.action(&start, output.action.as_ref(), false)?;
            if output.action.is_some() {
                ensure!(action == "StartSurvival");
                ensure!(
                    clicks == ["单人游戏", "生存世界"],
                    "Survival menu click sequence mismatch"
                );
                break;
            }
            ensure!(!c.finish_ui(output, true, None, &NoPointer));
            let next = route.advance(Page {
                layout: &layout,
                frame: &frame,
                after: c.ui.check_panel(),
                focus: c.ui.menu.focused_label(),
                capture: c.game.capture(),
                consumes: c.ui.consumes(),
                sample: None,
            })?;
            if let Some(batch) = next {
                if let input::Batch::Down(label, _) = batch {
                    clicks.push(label);
                }
                batch.send(&mut c, &mut keys, dpi)?;
            }
        }
        ensure!(route.stage == Stage::Released(Target::Survival));
        ensure!(c.ui.menu.panel() == Panel::Busy && c.game.frame().flow == Flow::Home);
        ensure!(!c.game.frame().local_running && !c.game.frame().connected);
        ensure!(fs::read_dir(user)?.count() == 0);
    }
    Ok(())
}

#[test]
fn forbid_unexpected_actions_paths_and_world_requests() -> Result<()> {
    let start = menu::startup(&user())?;
    let mut route = Route::default();
    let action = |s: Startup| Action::Start(Box::new(s));
    let mut single = start.clone();
    single.launch.mode = Launch::Survival;
    ensure!(route
        .action(&start, Some(&action(single.clone())), false)
        .is_err());
    route.stage = Stage::Released(Target::Survival);
    ensure!(route.action(&start, None, false).is_err());
    ensure!(route
        .action(&start, Some(&action(single.clone())), true)
        .is_err());
    for mode in [
        Launch::Demo,
        Launch::Sandbox,
        Launch::Multiplayer,
        Launch::Menu,
    ] {
        let mut wrong = single.clone();
        wrong.launch.mode = mode;
        ensure!(route.action(&start, Some(&action(wrong)), false).is_err());
    }
    single.paths.save_override = None;
    ensure!(route.action(&start, Some(&action(single)), false).is_err());
    route.stage = Stage::Sending;
    ensure!(route.action(&start, None, true)? == "Chat");
    ensure!(route.action(&start, None, false).is_err());
    route.stage = Stage::Released(Target::Exit);
    ensure!(route
        .action(&start, Some(&Action::RequestExit), false)
        .is_err());
    Ok(())
}

#[test]
fn reject_stale_life_echo_or_position() -> Result<()> {
    let before = Sample {
        session: 2,
        source: 1,
        life: 1,
        slot: 8,
        tick: 30,
        echo: Some(28),
        ..Default::default()
    };
    let reopened = Sample {
        session: 5,
        source: 2,
        echo: None,
        ..before
    };
    reopened.reopened(before)?;
    for wrong in [
        Sample {
            source: 1,
            ..reopened
        },
        Sample {
            session: 2,
            ..reopened
        },
        Sample {
            life: 2,
            ..reopened
        },
        Sample {
            slot: 0,
            ..reopened
        },
        Sample {
            echo: Some(28),
            ..reopened
        },
    ] {
        ensure!(wrong.reopened(before).is_err());
    }
    for wrong in [
        Sample {
            source: 2,
            ..before
        },
        Sample {
            echo: Some(29),
            ..before
        },
        Sample {
            inventory: 1,
            ..before
        },
        Sample {
            terrain: 1,
            ..before
        },
    ] {
        ensure!(wrong.follows(before).is_err());
    }
    let mut moved = before;
    moved.predicted[0] = 0.1;
    ensure!(moved.stationary(before).is_err());
    moved = before;
    moved.position[2] = 0.1;
    ensure!(moved.stationary(before).is_err());
    Ok(())
}

fn layout(panel: Panel, labels: &[&str]) -> Layout {
    let ctx = egui::Context::default();
    let mut full = ctx.run_ui(egui::RawInput::default(), |ui| {
        for label in labels {
            ui.label(*label);
        }
    });
    full.textures_delta.clear();
    Layout::inspect(
        &Output {
            full,
            action: None,
            cue: None,
            consumed: true,
            ui: None,
        },
        panel,
        panel == Panel::Journal,
        true,
        1,
    )
}

#[test]
fn reject_wrong_page_duplicate_echo_or_unready_near() -> Result<()> {
    let mut route = Route::default();
    let s = Sample {
        tick: 12,
        ack: 1,
        life: 1,
        ..Default::default()
    };
    let mut frame = presented(Flow::World);
    let hud = layout(Panel::None, &["HP 100", "饱食 99", "左键开始控制视角"]);
    fn page<'a>(frame: &'a Presented, layout: &'a Layout, sample: Sample) -> Page<'a> {
        Page {
            frame,
            layout,
            sample: Some(sample),
            after: Panel::None,
            focus: None,
            capture: Capture::Free,
            consumes: false,
        }
    }
    route.stage = Stage::Entering;
    frame.solid = 1;
    frame.scene = Scene {
        columns: 49,
        current: 391,
        pending: 0,
    };
    ensure!(route.advance(page(&frame, &hud, s))?.is_none() && route.shot.is_none());
    frame.scene.current = 392;
    frame.scene.pending = 1;
    ensure!(route.advance(page(&frame, &hud, s))?.is_none() && route.shot.is_none());
    frame.scene.pending = 0;
    ensure!(route.advance(page(&frame, &hud, s))?.is_none() && route.shot == Some("hud.png"));
    frame.saved = true;
    let body = layout(Panel::Body, &["身体状况", "返回背包  B"]);
    ensure!(route.advance(page(&frame, &body, s)).is_err());
    let mut route = Route::default();
    route.stage = Stage::Echo;
    frame.saved = false;
    let duplicate = layout(
        Panel::Journal,
        &["行动记录", "发送", "Player 1: 河谷w7", "Player 1: 河谷w7"],
    );
    ensure!(duplicate.echoes == 2);
    let echo = Sample {
        echo: Some(11),
        ..s
    };
    ensure!(route.advance(page(&frame, &duplicate, echo)).is_err());
    Ok(())
}
