//! Exercise virtual keys and panel intents through Controller, loopback TLS QUIC, local server and save reopening.
use exa_native_client::{
    controller::{Effects, Ui},
    input::{Button, Capture, Direction, Edge, Event, Key, Mode, Panel},
    inventory::{Action, Chest, Click, Gather, Shortcut, Slot, Target},
    settings::{Mode as Launch, Startup},
    Command, CommandError, Controller, Flow, Frame,
};
use exa_protocol::{BodyPart, BANDAGE, BERRIES, CHEST, CROWBAR};
use std::{
    fs,
    path::{Path, PathBuf},
    thread,
    time::{Duration, Instant, SystemTime, UNIX_EPOCH},
};

fn wait(game: &mut Controller, done: impl Fn(&Frame<'_>) -> bool) {
    let until = Instant::now() + Duration::from_secs(45);
    loop {
        assert_eq!(game.tick(0.), Effects::default());
        let f = game.frame();
        if done(&f) {
            return;
        }
        assert!(
            Instant::now() < until && !matches!(f.flow, Flow::Home | Flow::Exited),
            "Session wait failed: {f:?}"
        );
        thread::sleep(Duration::from_millis(5));
    }
}

fn tap(game: &mut Controller, key: Key) -> Effects<'static> {
    let event = |edge| Event::Key {
        physical: key,
        logical: key,
        edge,
        modifiers: Default::default(),
    };
    let effects = game.event(event(Edge::Press), false);
    assert_eq!(game.event(event(Edge::Release), true), Effects::default());
    effects
}

fn submit(game: &mut Controller, action: Action) -> Result<(), CommandError> {
    game.dispatch(game.frame().scope, Command::Inventory(action))
        .dispatch
        .unwrap()
}

fn shortcut(game: &mut Controller, key: Key) {
    let intent = tap(game, key).intent.unwrap();
    let Some(Shortcut::Submit(action)) = intent.inventory else {
        panic!("key did not produce an item or survival request {key:?}");
    };
    assert_eq!(
        game.dispatch(intent.scope, Command::Inventory(action))
            .dispatch,
        Some(Ok(()))
    );
}

fn receipt(game: &mut Controller, id: u64) {
    wait(game, |f| {
        f.world.survival.as_ref().unwrap().needs.request_id == id
    });
    let inventory = game.inventory().unwrap();
    let n = inventory.body().unwrap().needs;
    assert!(!n.feedback.is_empty());
    eprintln!(
        "survival request {} {} inventory revision {}",
        id,
        n.feedback,
        game.frame().world.inventory.revision
    );
}

fn isolated() -> (Controller, Startup, PathBuf) {
    let root = std::env::var_os("EXA_HOST_TEST_DIR").map_or_else(
        || Path::new(env!("CARGO_MANIFEST_DIR")).join("../../target/native-inventory"),
        PathBuf::from,
    );
    let stamp = SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .unwrap()
        .as_nanos();
    let dir = root.join(format!("inventory-{}-{stamp}", std::process::id()));
    fs::create_dir_all(&root).unwrap();
    fs::create_dir(&dir).unwrap();
    eprintln!("isolated survival world {dir:?}");
    let start = Startup::resolve(["--singleplayer", "--survival"], &dir, Some(&dir), |key| {
        (key == "EXA_SAVE_PATH").then(|| dir.join("world.bin").into_os_string())
    })
    .unwrap();
    let (mut game, _) =
        Controller::open_with_launcher(&start, Mode::Virtual, exa_local_server::start).unwrap();
    assert!(game.set_identity_path(dir.join("id")));
    let _ = game.focus(true);
    let _ = game.menu_presented();
    let _ = game.menu_presented();
    wait(&mut game, |f| f.world.ready && f.world.body.grounded);
    (game, start, dir)
}

#[test]
fn survival_receipts_split_move_stale_click_and_reopen() {
    let (mut game, start, dir) = isolated();
    let id = fs::read(dir.join("id")).unwrap();
    let inventory = game.inventory().unwrap();
    let tool = inventory.stack(Slot::Player(0)).unwrap();
    assert_eq!(tool.entry.item_id, CROWBAR);
    assert!(tool.entry.instance.is_some() && tool.definition.unwrap().durability_max.is_some());
    assert!(inventory.load().unwrap().mass_g > 0);
    assert_eq!(inventory.body().unwrap().bandages, 2);
    assert_eq!(
        game.event(Event::Button(Button::Left, Edge::Press), false),
        Effects::default()
    );
    let _ = game.event(Event::Button(Button::Left, Edge::Release), true);

    shortcut(&mut game, Key::K);
    assert!(game.inventory().unwrap().provision_pending());
    assert!(tap(&mut game, Key::K).intent.is_none());
    assert_eq!(game.inventory().unwrap().body().unwrap().bandages, 2);
    receipt(&mut game, 1);
    let inventory = game.inventory().unwrap();
    assert_eq!(inventory.body().unwrap().bandages, 4);
    assert_eq!(
        inventory.stack(Slot::Player(8)).unwrap().entry.item_id,
        BANDAGE
    );
    shortcut(&mut game, Key::K);
    receipt(&mut game, 2);
    assert_eq!(game.inventory().unwrap().body().unwrap().bandages, 4);
    assert!(
        game.inventory()
            .unwrap()
            .body()
            .unwrap()
            .needs
            .feedback
            .contains("还需"),
        "Missing remaining recovery time"
    );
    let original = game.frame().world.inventory.slots[0].clone();
    shortcut(&mut game, Key::U);
    receipt(&mut game, 3);
    assert!(
        game.inventory()
            .unwrap()
            .body()
            .unwrap()
            .needs
            .feedback
            .contains("物品已变化"),
        "Missing changed item warning"
    );
    assert_eq!(game.frame().world.inventory.slots[0], original);
    shortcut(&mut game, Key::Z);
    receipt(&mut game, 4);
    assert_eq!(
        game.inventory()
            .unwrap()
            .body()
            .unwrap()
            .needs
            .rest
            .unwrap()
            .action_id,
        4
    );
    shortcut(&mut game, Key::Z);
    receipt(&mut game, 5);
    assert!(game
        .inventory()
        .unwrap()
        .body()
        .unwrap()
        .needs
        .rest
        .is_none());

    assert_eq!(tap(&mut game, Key::Digit(3)).dispatch, Some(Ok(())));
    wait(&mut game, |f| {
        f.world.inventory.selected == 2 && f.world.survival.as_ref().unwrap().needs.water < 10_000
    });
    let drinks = game.frame().world.inventory.slots[2]
        .as_ref()
        .unwrap()
        .quantity;
    shortcut(&mut game, Key::U);
    assert!(game.inventory().unwrap().use_stack(2).is_none());
    assert!(tap(&mut game, Key::U).intent.is_none());
    receipt(&mut game, 6);
    assert!(!game.inventory().unwrap().provision_pending());
    assert_eq!(
        game.frame().world.inventory.slots[2]
            .as_ref()
            .unwrap()
            .quantity,
        drinks - 1
    );
    assert_eq!(tap(&mut game, Key::Digit(1)).dispatch, Some(Ok(())));
    wait(&mut game, |f| f.world.inventory.selected == 0);

    let [x, y, z] = game.frame().world.body.position.map(|v| v.floor() as i32);
    for target in [
        [x + 1, y - 1, z],
        [x - 1, y - 1, z],
        [x, y - 1, z + 1],
        [x, y - 1, z - 1],
    ] {
        aim(&mut game, target);
        if game.inventory().unwrap().gather_hint() == Some(Gather::Berries) {
            break;
        }
    }
    assert_eq!(
        game.inventory().unwrap().gather_hint(),
        Some(Gather::Berries)
    );
    shortcut(&mut game, Key::H);
    assert!(tap(&mut game, Key::H).intent.is_none());
    receipt(&mut game, 7);
    assert!(game
        .frame()
        .world
        .inventory
        .iter()
        .any(|s| s.item_id == BERRIES && s.quantity == 1));
    shortcut(&mut game, Key::H);
    receipt(&mut game, 8);
    let n = game.inventory().unwrap().body().unwrap().needs;
    assert!(n.feedback.starts_with("此处还需等待 ") && n.forage_in > 0);

    let _ = tap(&mut game, Key::Tab);
    let _ = game.set_ui(Ui {
        panel: Panel::Inventory,
        ..Ui::default()
    });
    shortcut(&mut game, Key::Arrow(Direction::Right));
    assert_eq!(game.inventory().unwrap().cursor(), Some(Slot::Player(0)));
    shortcut(&mut game, Key::Arrow(Direction::Left));
    assert_eq!(game.inventory().unwrap().cursor(), Some(Slot::Player(8)));
    shortcut(&mut game, Key::Space);
    assert_eq!(game.inventory().unwrap().held().unwrap().quantity(), 2);
    shortcut(&mut game, Key::Arrow(Direction::Down));
    shortcut(&mut game, Key::Enter);
    wait(&mut game, |f| {
        f.world.inventory.slots[17]
            .as_ref()
            .is_some_and(|s| s.item_id == BANDAGE && s.quantity == 2)
    });
    let inventory = game.inventory().unwrap();
    assert_eq!(inventory.stack(Slot::Player(8)).unwrap().entry.quantity, 2);
    let old = inventory.use_stack(1).unwrap();
    let select = inventory.click(Slot::Player(17), Click::Left).unwrap();
    submit(&mut game, select).unwrap();
    let _ = game.focus(false);
    let _ = game.focus(true);
    assert!(game.inventory().unwrap().held().is_none());
    assert_eq!(submit(&mut game, old), Err(CommandError::Stale));

    let _ = tap(&mut game, Key::B);
    let _ = game.set_ui(Ui {
        panel: Panel::Body,
        ..Ui::default()
    });
    shortcut(&mut game, Key::Arrow(Direction::Up));
    assert_eq!(
        game.inventory().unwrap().body().unwrap().selected,
        BodyPart::LeftLeg
    );
    assert_eq!(
        tap(&mut game, Key::Enter).intent.unwrap().inventory,
        Some(Shortcut::Unavailable)
    );
    let old = game.inventory().unwrap().claim().unwrap();
    let slots = game.frame().world.inventory.slots.clone();
    let _ = game.disconnect();
    assert!(game.inventory().is_none());
    wait(&mut game, |f| f.flow == Flow::Home && !f.shutdown_pending);
    assert!(!game.frame().local_error && dir.join("world.bin").is_file());
    let _ = game.start(&start, Launch::Survival).unwrap();
    wait(&mut game, |f| f.world.ready);
    assert_eq!(fs::read(dir.join("id")).unwrap(), id);
    assert_eq!(game.frame().world.inventory.slots, slots);
    assert_eq!(game.frame().world.inventory.revision, 0);
    let items = game.inventory().unwrap();
    let n = items.body().unwrap().needs;
    assert!(n.claim_in > 0 && n.forage_in > 0 && n.feedback.is_empty());
    assert_eq!(n.request_id, 0);
    assert!(!items.provision_pending());
    assert_eq!(submit(&mut game, old), Err(CommandError::Stale));
    eprintln!("same identity reopened with all 36 slots and tool instances preserved");
    let _ = game.request_exit();
    wait(&mut game, |f| {
        f.flow == Flow::Exited && !f.local_running && !f.shutdown_pending
    });
}

fn aim_at_spawn_chest(game: &mut Controller) -> [i32; 3] {
    let _ = game.event(Event::Button(Button::Left, Edge::Press), false);
    let _ = game.event(Event::Button(Button::Left, Edge::Release), true);
    assert_eq!(game.capture(), Capture::Captured);
    let world = game.frame().world;
    let [x, y, z] = world.body.position.map(|v| v.floor() as i32);
    let target = (x - 3..=x + 3)
        .flat_map(|i| (z - 3..=z + 3).flat_map(move |j| (y - 1..=y + 1).map(move |k| [i, k, j])))
        .find(|&p| world.terrain.get(p) == CHEST)
        .expect("natural chest near spawn");
    aim(game, target);
    assert_eq!(
        game.inventory().unwrap().target(),
        Some(Target::Container(target))
    );
    target
}

fn aim(game: &mut Controller, target: [i32; 3]) {
    let camera = game.camera().unwrap();
    let [dx, dy, dz]: [f32; 3] = std::array::from_fn(|i| target[i] as f32 + 0.5 - camera.eye[i]);
    let _ = game.event(
        Event::Motion {
            dx: f64::from(dx.atan2(-dz) - camera.view.yaw) / 0.0025,
            dy: f64::from(camera.view.pitch - dy.atan2(dx.hypot(dz))) / 0.0025,
        },
        false,
    );
}

fn open(game: &mut Controller) {
    let p = aim_at_spawn_chest(game);
    shortcut(game, Key::E);
    assert_eq!(game.capture(), Capture::Free);
    assert_eq!(game.inventory().unwrap().chest(), Some(Chest::Waiting(p)));
    let _ = game.set_ui(Ui {
        panel: Panel::RequestingChest,
        ..Ui::default()
    });
    wait(game, |f| {
        f.world.container.as_ref().is_some_and(|c| c.position == p)
    });
    let _ = game.set_ui(Ui {
        panel: Panel::Chest,
        ..Ui::default()
    });
    assert_eq!(game.inventory().unwrap().chest(), Some(Chest::Open(p)));
}

#[test]
fn chest_lifetime_and_exact_tool_transfer() {
    let (mut game, start, _) = isolated();
    let tool = game.frame().world.inventory.slots[0].clone().unwrap();
    let p = aim_at_spawn_chest(&mut game);
    shortcut(&mut game, Key::E);
    let late = game.inventory().unwrap().close().unwrap();
    let _ = game.focus(false);
    let _ = game.focus(true);
    assert!(game.inventory().unwrap().chest().is_none());
    open(&mut game);
    assert_eq!(submit(&mut game, late), Err(CommandError::Stale));
    let v = game.inventory().unwrap();
    assert!(v.container().unwrap().items.is_empty());
    let deposit = v.click(Slot::Player(0), Click::Quick).unwrap();
    submit(&mut game, deposit).unwrap();
    wait(&mut game, |f| {
        f.world.inventory.slots[0].is_none()
            && f.world
                .container
                .as_ref()
                .is_some_and(|c| c.revision == 1 && c.items.first() == Some(&tool))
    });
    let v = game.inventory().unwrap();
    let drag = v.drag(Slot::Chest(0)).unwrap();
    let select = v.click(Slot::Chest(0), Click::Left).unwrap();
    submit(&mut game, select).unwrap();
    assert!(game.inventory().unwrap().held().is_some());
    let _ = game.focus(false);
    let _ = game.focus(true);
    assert!(game.inventory().unwrap().held().is_none());
    wait(&mut game, |f| f.world.container.is_none());
    open(&mut game);
    let v = game.inventory().unwrap();
    assert!(v.drop_on(drag, Slot::Player(12)).is_none());
    let drag = v.drag(Slot::Chest(0)).unwrap();
    let _ = game.set_ui(Ui {
        panel: Panel::Inventory,
        ..Ui::default()
    });
    assert!(game.inventory().unwrap().container().is_none());
    wait(&mut game, |f| f.world.container.is_none());
    let _ = game.set_ui(Ui::default());
    open(&mut game);
    assert!(game
        .inventory()
        .unwrap()
        .drop_on(drag, Slot::Player(12))
        .is_none());
    let old = game.inventory().unwrap().drag(Slot::Chest(0)).unwrap();
    let _ = game.disconnect();
    wait(&mut game, |f| f.flow == Flow::Home && !f.shutdown_pending);
    assert!(!game.frame().local_error);
    let _ = game.start(&start, Launch::Survival).unwrap();
    wait(&mut game, |f| f.world.ready && f.world.body.grounded);
    assert!(game.inventory().unwrap().chest().is_none());
    open(&mut game);
    let v = game.inventory().unwrap();
    assert!(v.drop_on(old, Slot::Player(12)).is_none());
    let before = v.container().unwrap().revision;
    let take = v
        .drop_on(v.drag(Slot::Chest(0)).unwrap(), Slot::Player(12))
        .unwrap();
    submit(&mut game, take).unwrap();
    wait(&mut game, |f| {
        f.world.inventory.slots[12].as_ref() == Some(&tool)
            && f.world
                .container
                .as_ref()
                .is_some_and(|c| c.items.is_empty() && c.revision > before)
    });
    eprintln!("stored in chest {p:?} before reopening and recovered original UUID and durability in slot 13");
    shortcut(&mut game, Key::Escape);
    wait(&mut game, |f| f.world.container.is_none());
    let _ = game.request_exit();
    wait(&mut game, |f| {
        f.flow == Flow::Exited && !f.local_running && !f.shutdown_pending
    });
}
