use super::*;
use crate::ui::Status;
use exa_native_client::{settings::Settings, Controller};
use exa_native_ui::Action;
use route::LARGE;
use std::time::{SystemTime, UNIX_EPOCH};

fn fresh_user() -> PathBuf {
    let stamp = SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .unwrap()
        .as_nanos();
    let user = Path::new(env!("CARGO_MANIFEST_DIR"))
        .join("../../target")
        .join(format!("m5e1-ui-{}-{stamp}", std::process::id()));
    fs::create_dir(&user).unwrap();
    user
}

#[test]
fn layouts_follow_the_virtual_route_and_only_save_scale() -> Result<()> {
    for dpi in [1., 1.25] {
        let user = fresh_user();
        let start = startup(&user)?;
        let (mut game, file) = Controller::open(&start, Mode::Virtual)?;
        ensure!(game.set_identity_path(user.join("client.uuid")));
        let mut status = Status::new(&start, file, Mode::Virtual);
        status.install_for_layout_test();
        let mut c = Controls::new(game, Mode::Virtual, status);
        let mut route = Route::default();
        let mut keys = Keys::default();
        let mut size = LARGE;
        let mut planned = Vec::new();
        let mut times = Vec::new();
        let mut actions = Vec::new();
        // Verify layout, commands and capture plans without a window, presentation, readbacks, evidence logs or networking.
        for tick in 0..120 {
            c.ui.input.composition.end_batch();
            offline(&c)?;
            let mut output = c.ui.run(&c.game.frame(), size, dpi);
            let layout = Layout::inspect(&output);
            output.full.textures_delta.clear();
            let action = route.action(output.action.as_ref(), &c.ui.file.values)?;
            if action != "None" {
                actions.push(action);
            }
            let closing = c.finish_ui(output, false, None, &NoPointer);
            offline(&c)?;
            let shot = route.shot(size);
            let seconds = tick as f32 * 0.05;
            if shot.is_some() {
                times.push(seconds);
                assert_eq!(
                    size,
                    if shot == Some("small.png") {
                        RESIZED
                    } else {
                        LARGE
                    }
                );
            }
            planned.extend(shot);
            let next = route.advance(
                size,
                seconds,
                c.ui.menu.panel(),
                c.ui.menu.focused_label(),
                &layout,
                shot.is_some(),
            )?;
            if let Some(input) = next {
                input.send(&mut c, &mut keys, dpi, || size = RESIZED)?;
            }
            if closing {
                break;
            }
        }
        assert_eq!(route.stage, Stage::Done);
        assert_eq!(c.game.frame().flow, Flow::Exited);
        assert_eq!(planned, SHOTS);
        assert!(times[1] - times[0] >= 1.);
        assert_eq!(actions, ["Settings", "RequestExit"]);
        assert_eq!(c.ui.file.values.scale, UiScale::Percent100);
        assert_eq!(start.open_settings()?.values, c.ui.file.values);
        assert_eq!(fs::read_dir(user)?.count(), 1);
    }
    Ok(())
}

#[test]
fn reject_world_actions_even_after_the_menu_is_ready() {
    let start = startup(&fresh_user()).unwrap();
    let mut route = Route::default();
    let settings = Settings::default();
    for stage in [Stage::Single, Stage::Multi, Stage::Saving, Stage::Exiting] {
        route.stage = stage;
        for action in [
            Action::Start(Box::new(start.clone())),
            Action::Disconnect,
            Action::Settings(settings.clone()),
        ] {
            assert!(route.action(Some(&action), &settings).is_err());
        }
    }
}

#[test]
fn run_names_are_strict_and_readbacks_require_stability() {
    assert!(run_id(Path::new("r10-native-0123456789abcdef0123456789abcdef")).is_ok());
    for bad in [
        "r10-native-0123456789abcdef0123456789abcdeF",
        "r10-native-0123456789abcdef0123456789abcde",
        "r10-native-0123456789abcdef0123456789abcdeg",
        "0123456789abcdef0123456789abcdef",
    ] {
        assert!(run_id(Path::new(bad)).is_err());
    }
    let mut route = Route::default();
    route.stage = Stage::River;
    assert!(route.shot(LARGE).is_none());
    assert!(route.shot(RESIZED).is_none());
}
