use exa_client_runtime::{
    controller::{ActionNotice, Contact, Effects, Gesture, Ui},
    input::{Button, Capture, Command as Intent, Cursor, Edge, Event, Focus, Key, Mode, Panel},
    settings::{Mode as Launch, Startup},
    Command, CommandError, Controller, Flow, Frame,
};
use exa_client_session::local_server::{LocalEvent, LocalServer};
use exa_protocol::{GameMode, PlayerInput, AIR};
use exa_simulation::{targeting::target_block, DT, EYE_HEIGHT};
use std::{
    fs,
    path::PathBuf,
    thread,
    time::{Duration, Instant},
};

fn isolated(args: &[&str]) -> (Startup, PathBuf) {
    let dir = exa_host_fixtures::host_dir::create("controller", false);
    let start = Startup::resolve(args, &dir, Some(&dir), |key| {
        (key == "EXA_SAVE_PATH").then(|| dir.join("world.bin").into_os_string())
    })
    .unwrap();
    (start, dir)
}

fn quiet(out: Effects<'_>) {
    assert_eq!(out, Effects::default());
}

fn click(game: &mut Controller, button: Button) -> Effects<'static> {
    let out = game.event(Event::Button(button, Edge::Press), false);
    quiet(game.event(Event::Button(button, Edge::Release), true));
    out
}

fn key(game: &mut Controller, key: Key, edge: Edge) -> Effects<'static> {
    game.event(
        Event::Key {
            physical: key,
            logical: key,
            edge,
            modifiers: Default::default(),
        },
        false,
    )
}

fn tap(game: &mut Controller, k: Key) -> Effects<'static> {
    let out = key(game, k, Edge::Press);
    quiet(key(game, k, Edge::Release));
    out
}

#[test]
fn demo_view_interpolation_and_modal_input_use_one_clock() {
    let (start, _) = isolated(&["--demo", "--yaw", "90", "--fov", "84", "--capture", "a.png"]);
    let (mut game, mut file) = Controller::open(&start, Mode::Native).unwrap();
    assert!(game.frame().demo);
    let initial = game.camera().unwrap();
    assert_eq!(initial.view.yaw, std::f32::consts::FRAC_PI_2);
    assert_eq!(initial.view.pitch, -0.1);
    assert_eq!(initial.fov_degrees, 84.);
    assert_eq!(game.capture(), Capture::Free);
    quiet(game.focus(true));
    quiet(click(&mut game, Button::Left));
    assert_eq!(game.capture(), Capture::Captured);
    for button in [Button::Left, Button::Right] {
        quiet(click(&mut game, button));
    }
    quiet(game.event(Event::Wheel(1.), false));
    for key in [Key::Digit(2), Key::P, Key::R] {
        quiet(tap(&mut game, key));
    }
    assert!(game.take_gesture().is_none() && game.action_notice().is_none());
    quiet(key(&mut game, Key::W, Edge::Press));
    quiet(game.tick(1.5 * DT));
    let [x, y, z] = game.frame().render_position;
    assert!(x > initial.eye[0] && x < game.frame().world.body.position[0]);
    assert_eq!(game.camera().unwrap().eye, [x, y + EYE_HEIGHT, z]);
    file.values.set_sensitivity(2.).unwrap();
    file.values.set_fov(95.).unwrap();
    game.apply_settings(&file.values);
    quiet(game.event(Event::Motion { dx: 40., dy: -20. }, false));
    let now = game.camera().unwrap();
    assert_eq!(now.fov_degrees, 95.);
    assert!((now.view.yaw - initial.view.yaw - 0.2).abs() < 1e-6);
    assert!(now.view.pitch.abs() < 1e-6);
    let build = tap(&mut game, Key::B).intent.unwrap();
    assert_eq!(build.view, now.view);
    assert_eq!(build.command, Intent::Open(Panel::Build));
    assert_eq!(game.capture(), Capture::Captured);
    let pause = tap(&mut game, Key::Escape).intent.unwrap();
    assert_eq!(pause.command, Intent::Open(Panel::Pause));
    assert_ne!(pause.scope, build.scope);
    quiet(game.set_ui(Ui {
        panel: Panel::Pause,
        ..Ui::default()
    }));
    quiet(click(&mut game, Button::Left));
    // Menus leave gravity and collision active. Compare each neutral step with the production session.
    let mut neutral = exa_client_session::session::Session::default();
    neutral.load_demo();
    neutral.model.body = game.frame().world.body;
    for _ in 0..2 {
        neutral.input(PlayerInput {
            yaw: now.view.yaw,
            pitch: now.view.pitch,
            ..Default::default()
        });
    }
    quiet(game.tick(2. * DT));
    assert_eq!(game.frame().world.body, neutral.model.body);
    quiet(game.set_ui(Ui::default()));
    assert_eq!(game.capture(), Capture::Free);
    quiet(game.disconnect());
    assert!(game.camera().is_none());
    quiet(game.request_exit());
    assert_eq!(game.frame().flow, Flow::Exited);
}

#[test]
fn native_requests_require_click_and_matching_receipt_even_across_frames() {
    let (start, _) = isolated(&["--demo"]);
    let (mut game, _) = Controller::open(&start, Mode::Native).unwrap();
    quiet(game.focus(true));
    quiet(game.event(Event::Button(Button::Left, Edge::Press), true));
    quiet(game.event(Event::Button(Button::Left, Edge::Release), true));
    assert_eq!(game.capture(), Capture::Free);
    let Some(Cursor::Request(first)) = click(&mut game, Button::Left).cursor else {
        panic!()
    };
    quiet(game.tick(DT));
    assert_eq!(game.capture(), Capture::Pending(first));
    assert_eq!(game.focus(false).cursor, Some(Cursor::Release(first)));
    quiet(game.focus(true));
    let Some(Cursor::Request(next)) = click(&mut game, Button::Left).cursor else {
        panic!()
    };
    assert_ne!(first, next);
    quiet(game.capture_result(next, true));
    assert_eq!(
        game.capture_result(first, true).cursor,
        Some(Cursor::Release(first))
    );
    assert_eq!(game.capture(), Capture::Captured);
    assert_eq!(game.tick(f32::NAN).cursor, Some(Cursor::Release(next)));
    assert_eq!(game.capture(), Capture::Free);
    quiet(game.request_exit());
}

#[test]
fn cold_menu_cancellation_and_connection_errors_return_control() {
    let (mut start, dir) = isolated(&["--connect", "--server", "invalid"]);
    let (mut game, _) = Controller::open(&start, Mode::Virtual).unwrap();
    assert!(game.set_identity_path(dir.join("id")));
    quiet(game.menu_presented());
    quiet(game.tick(2.));
    assert_eq!(game.frame().flow, Flow::Entering);
    assert!(!game.frame().connected);
    quiet(game.disconnect());
    quiet(game.menu_presented());
    assert_eq!(game.frame().flow, Flow::Home);
    assert!(!game.frame().status.contains("failed"));
    quiet(game.start(&start, Launch::Multiplayer).unwrap());
    assert_eq!(game.frame().flow, Flow::Home);
    assert!(game.frame().status.contains("failed"));
    assert!(!dir.join("id").exists());

    let mut server =
        exa_local_server::start(dir.join("remote.bin"), exa_protocol::GameMode::Sandbox).unwrap();
    let next = |server: &mut LocalServer| {
        let deadline = Instant::now() + Duration::from_secs(30);
        loop {
            if let Some(event) = server.poll() {
                return event;
            }
            assert!(Instant::now() < deadline);
            thread::sleep(Duration::from_millis(5));
        }
    };
    let LocalEvent::Ready(address, certificate) = next(&mut server) else {
        panic!("loopback server failed to start");
    };
    start.launch.server = address.to_string();
    start.launch.certificate = dir.join("remote.der");
    fs::write(&start.launch.certificate, certificate).unwrap();
    quiet(game.start(&start, Launch::Multiplayer).unwrap());
    wait(&mut game, |f| f.world.ready);
    assert!(game.frame().connected && !game.frame().local_running);
    assert!(dir.join("id").is_file());
    assert_eq!(game.capture(), Capture::Free);
    quiet(game.request_exit());
    wait(&mut game, |f| f.flow == Flow::Exited && !f.shutdown_pending);
    server.stop();
    assert!(matches!(next(&mut server), LocalEvent::Finished(Ok(()))));
}

fn wait(game: &mut Controller, done: impl Fn(&Frame<'_>) -> bool) {
    let deadline = Instant::now() + Duration::from_secs(30);
    loop {
        quiet(game.tick(0.));
        let f = game.frame();
        if done(&f) {
            return;
        }
        assert!(
            Instant::now() < deadline && !matches!(f.flow, Flow::Home | Flow::Exited),
            "Session wait failed: {f:?}"
        );
        thread::sleep(Duration::from_millis(5));
    }
}

fn aim(game: &mut Controller, target: [i32; 3]) {
    let camera = game.camera().unwrap();
    let [x, y, z]: [f32; 3] = std::array::from_fn(|i| target[i] as f32 + 0.5 - camera.eye[i]);
    let dx = f64::from(x.atan2(-z) - camera.view.yaw) / 0.0025;
    let dy = f64::from(camera.view.pitch - y.atan2(x.hypot(z))) / 0.0025;
    quiet(game.event(Event::Motion { dx, dy }, false));
    let model = game.frame().world;
    let view = game.camera().unwrap().view;
    let hit = target_block(&model.terrain, model.body.position, view.yaw, view.pitch).unwrap();
    assert_eq!(hit.position, target);
}

#[test]
fn early_exit_cannot_be_replaced_by_a_start_before_the_menu_is_ready() {
    let (start, dir) = isolated(&[]);
    let (mut game, _) =
        Controller::open_with_launcher(&start, Mode::Virtual, exa_local_server::start).unwrap();
    assert!(game.set_identity_path(dir.join("client.uuid")));
    quiet(
        game.enter_destination(exa_client_runtime::Destination::Singleplayer {
            save: dir.join("world.bin"),
            name: "Explorer".into(),
            mode: GameMode::Sandbox,
        }),
    );
    quiet(game.request_exit());
    assert_eq!(game.frame().flow, Flow::Stopping);
    quiet(game.start(&start, Launch::Multiplayer).unwrap());
    quiet(game.menu_presented());
    quiet(game.menu_presented());
    assert_eq!(game.frame().flow, Flow::Stopping);
    wait(&mut game, |f| f.flow == Flow::Exited && !f.shutdown_pending);
}

#[test]
fn survival_cancellation_reentry_and_failed_save_keep_the_original_world() {
    let (start, dir) = isolated(&["--singleplayer", "--survival"]);
    let (mut game, _) =
        Controller::open_with_launcher(&start, Mode::Virtual, exa_local_server::start).unwrap();
    assert!(game.set_identity_path(dir.join("client.uuid")));
    quiet(game.menu_presented());
    quiet(game.menu_presented());
    quiet(game.disconnect());
    wait(&mut game, |f| f.flow == Flow::Home && !f.local_running);
    let save = dir.join("world.bin");
    let original = fs::read(&save).unwrap();
    quiet(game.start(&start, Launch::Survival).unwrap());
    wait(&mut game, |f| f.world.ready);
    let f = game.frame();
    assert_eq!(f.world.calendar.unwrap().0, GameMode::Survival);
    assert_eq!(f.world.survival.as_ref().unwrap().life.generation, 1);
    assert!(f.frontier_source.is_some() && f.world.online().unwrap().private().is_some());
    quiet(game.focus(true));
    assert_eq!(
        game.dispatch(game.frame().scope, Command::NewCharacter)
            .dispatch,
        Some(Err(CommandError::Unavailable))
    );
    quiet(click(&mut game, Button::Left));
    assert_eq!(
        tap(&mut game, Key::U).intent.unwrap().command,
        Intent::UseSlot(0)
    );
    assert_eq!(
        tap(&mut game, Key::V).intent.unwrap().command,
        Intent::Open(Panel::Frontier)
    );
    assert_eq!(game.capture(), Capture::Free);
    fs::create_dir(save.with_extension("tmp")).unwrap();
    quiet(game.request_exit());
    wait(&mut game, |f| f.flow == Flow::Home);
    assert!(game.frame().local_error);
    assert!(game.frame().status.contains("save single-player world"));
    assert_eq!(fs::read(save).unwrap(), original);
    quiet(game.request_exit());
    assert_eq!(game.frame().flow, Flow::Exited);
}

#[test]
fn singleplayer_clicks_chat_focus_and_reopen_reach_authority() {
    let (start, dir) = isolated(&["--singleplayer", "--yaw", "123"]);
    let (mut game, _) =
        Controller::open_with_launcher(&start, Mode::Virtual, exa_local_server::start).unwrap();
    assert!(game.set_identity_path(dir.join("client.uuid")));
    quiet(game.focus(true));
    quiet(game.menu_presented());
    quiet(game.tick(DT));
    assert!(!game.frame().local_running);
    quiet(game.menu_presented());
    assert!(game.frame().local_running);
    quiet(click(&mut game, Button::Left));
    wait(&mut game, |f| f.world.ready);
    let f = game.frame();
    assert!(f.connected && f.local_running && f.world.pending.is_empty());
    let view = game.camera().unwrap().view;
    assert_eq!([view.yaw, view.pitch], f.world.spawn_rotation);
    assert_eq!(game.capture(), Capture::Free);
    let [x, y, z] = f.world.body.position;
    let target = [x.floor() as i32 + 1, y.round() as i32 - 1, z.floor() as i32];
    let block = f.world.terrain.get(target);
    assert_ne!(block, AIR);
    assert!(f.world.inventory.is_empty());
    let generation = f.generation;
    let identity = fs::read(dir.join("client.uuid")).unwrap();
    assert!(f.frontier_source.is_some() && f.world.online().unwrap().private().is_none());
    quiet(click(&mut game, Button::Left));
    assert_eq!(game.take_gesture(), None);
    quiet(game.event(Event::Button(Button::Left, Edge::Press), true));
    quiet(game.event(Event::Button(Button::Left, Edge::Release), true));
    assert_eq!(game.take_gesture(), None);
    quiet(tap(&mut game, Key::V));
    aim(&mut game, target);

    // Latch F/G in Host, lose and restore focus before the fixed step and reject stale input on the next frame.
    quiet(key(&mut game, Key::W, Edge::Press));
    quiet(tap(&mut game, Key::F));
    quiet(game.tick(0.));
    assert_eq!(game.take_gesture(), Some(Gesture::Melee));
    assert_eq!(game.take_gesture(), None);
    quiet(tap(&mut game, Key::G));
    quiet(game.tick(0.));
    let stale = game.frame().scope;
    quiet(game.focus(false));
    quiet(game.focus(true));
    assert_eq!(game.take_gesture(), None);
    assert_eq!(
        game.dispatch(stale, Command::NewCharacter).dispatch,
        Some(Err(CommandError::Stale))
    );
    quiet(click(&mut game, Button::Left));
    quiet(game.tick(DT));
    let (seq, step) = *game.frame().world.pending.back().unwrap();
    assert!(!step.attack && !step.pickup && step.forward == 0.);
    wait(&mut game, |f| f.world.last_ack() >= seq);
    assert_eq!(game.frame().world.terrain.get(target), block);
    assert!(game.frame().world.inventory.is_empty());

    assert_eq!(click(&mut game, Button::Left).dispatch, Some(Ok(())));
    assert!(
        matches!(game.action_notice(), Some((_, ActionNotice::Waiting(s))) if s.contains("采集"))
    );
    assert_eq!(game.take_gesture(), Some(Gesture::Mine));
    wait(&mut game, |f| {
        f.world.terrain.get(target) == AIR && f.world.inventory.slots[0].is_some()
    });
    let mined = game.frame().world.inventory.slots[0].as_ref().unwrap();
    assert_eq!(mined.quantity, 1);
    let item = mined.item_id.clone();
    assert_eq!(
        game.take_feedback().contact,
        Some(Contact::Mine {
            cell: target,
            item: item.clone()
        })
    );
    assert!(game.take_feedback().contact.is_none());
    assert!(
        matches!(game.action_notice(), Some((_, ActionNotice::Inventory(s))) if s.ends_with("+1"))
    );
    let tick = game.frame().world.online().unwrap().tick().unwrap();
    wait(&mut game, |f| {
        f.world.online().unwrap().tick() >= Some(tick + 9)
    });
    aim(&mut game, [target[0], target[1] - 1, target[2]]);
    assert_eq!(click(&mut game, Button::Right).dispatch, Some(Ok(())));
    assert!(
        matches!(game.action_notice(), Some((_, ActionNotice::Waiting(s))) if s.contains("放置"))
    );
    assert_eq!(game.take_gesture(), Some(Gesture::Place));
    wait(&mut game, |f| {
        f.world.terrain.get(target) == block && f.world.inventory.is_empty()
    });
    assert_eq!(
        game.take_feedback().contact,
        Some(Contact::Place { cell: target, item })
    );
    assert!(
        matches!(game.action_notice(), Some((_, ActionNotice::Inventory(s))) if s.ends_with("−1"))
    );
    let missed = Command::EditBlock {
        yaw: 0.,
        pitch: 1.5,
        place: false,
    };
    assert!(matches!(
        game.dispatch(game.frame().scope, missed).dispatch,
        Some(Err(CommandError::NotSent(s))) if s == "未瞄准可操作的方块。"
    ));
    assert!(matches!(
        game.action_notice(),
        Some((_, ActionNotice::Problem("未发送 · 靠近并瞄准方块表面")))
    ));
    assert_eq!(tap(&mut game, Key::Digit(2)).dispatch, Some(Ok(())));
    wait(&mut game, |f| f.world.inventory.selected == 1);
    assert_eq!(
        game.dispatch(game.frame().scope, Command::SelectSlot(9))
            .dispatch,
        Some(Err(CommandError::Unavailable))
    );

    quiet(tap(&mut game, Key::F));
    quiet(tap(&mut game, Key::G));
    quiet(game.tick(0.));
    assert_eq!(game.take_gesture(), Some(Gesture::Pickup));
    assert!(!matches!(
        game.action_notice(),
        Some((_, ActionNotice::Waiting(_)))
    ));
    quiet(game.tick(2.25 * DT));
    assert!(
        matches!(game.action_notice(), Some((_, ActionNotice::Waiting(s))) if s.contains("拾取"))
    );
    assert_eq!(game.take_gesture(), None);
    let f = game.frame();
    let mut steps = f.world.pending.iter().rev();
    let (_, last) = steps.next().unwrap();
    let (_, first) = steps.next().unwrap();
    assert!(first.attack && first.pickup && !last.attack && !last.pickup);
    assert_eq!(
        tap(&mut game, Key::Slash).intent.unwrap().command,
        Intent::StartCommand
    );
    quiet(game.set_ui(Ui {
        panel: Panel::Journal,
        focus: Focus::Chat,
        ..Ui::default()
    }));
    assert!(game.action_notice().is_none());
    let text = "controller check";
    let typed = game.event(Event::Text(text), false).intent.unwrap();
    assert_eq!(typed.command, Intent::Text(text));
    let submit = tap(&mut game, Key::Enter).intent.unwrap();
    assert_eq!(submit.command, Intent::SubmitChat);
    assert_eq!(
        game.dispatch(submit.scope, Command::Chat(text.into()))
            .dispatch,
        Some(Ok(()))
    );
    wait(&mut game, |f| {
        f.world.log.iter().any(|e| e.text.contains(text))
    });

    quiet(game.disconnect());
    assert_eq!(game.frame().flow, Flow::Stopping);
    wait(&mut game, |f| f.flow == Flow::Home && !f.shutdown_pending);
    assert!(!game.frame().local_error && dir.join("world.bin").is_file());
    quiet(game.start(&start, Launch::Survival).unwrap());
    wait(&mut game, |f| f.world.ready);
    let f = game.frame();
    assert_ne!(generation, f.generation);
    assert_eq!(fs::read(dir.join("client.uuid")).unwrap(), identity);
    assert_eq!(f.world.calendar.unwrap().0, GameMode::Sandbox);
    assert_eq!(f.world.inventory.selected, 1);
    assert_eq!(f.world.terrain.get(target), block);
    assert_eq!(game.capture(), Capture::Free);
    quiet(game.request_exit());
    wait(&mut game, |f| {
        f.flow == Flow::Exited && !f.local_running && !f.shutdown_pending
    });
}
