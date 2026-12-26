//! Shared virtual controls and shutdown checks for isolated process circuits.
use super::*;
use exa_client_runtime::{inventory::Slot, settings::Mode as Launch};

pub(super) fn find(g: &Controller, origin: [i32; 3]) -> &Equipment {
    g.frame()
        .world
        .terrain
        .equipment
        .values()
        .find(|d| d.origin == origin)
        .unwrap()
}

pub(super) fn visible(d: &Driver, label: &str) {
    assert_eq!(
        d.complete.iter().filter(|s| s.as_str() == label).count(),
        1,
        "Missing or duplicate complete label: {label}"
    );
}

pub(super) fn inspect(
    d: &mut Driver,
    kind: Kind,
    origin: [i32; 3],
    feet: [f32; 3],
    point: [f32; 3],
    ready: impl Fn(&Controller) -> bool,
) {
    teleport(&mut d.game, feet, ready);
    let g = &mut d.game;
    let expected = find(g, origin);
    assert_eq!(expected.kind, kind);
    let (id, revision) = (expected.id, expected.revision);
    assert_eq!(g.capture(), Capture::Free);
    let _ = press(g, input::Button::Left);
    assert_eq!(g.capture(), Capture::Captured);
    aim(g, point);
    enter(d, id, revision);
}

pub(super) fn teleport(g: &mut Controller, feet: [f32; 3], ready: impl Fn(&Controller) -> bool) {
    let [x, y, z] = feet;
    thread::sleep(Duration::from_millis(600));
    let command = Command::Chat(format!("/tp {x} {y} {z}"));
    assert_eq!(g.dispatch(g.frame().scope, command).dispatch, Some(Ok(())));
    wait(g, |g| {
        let f = g.frame();
        f.world.body.grounded
            && f.world
                .body
                .position
                .into_iter()
                .zip(feet)
                .all(|(a, b)| (a - b).abs() < 0.1)
            && f.world.terrain.blocks.len() == 392
            && ready(g)
    });
}

pub(super) fn enter(d: &mut Driver, id: u64, revision: u64) {
    let g = &mut d.game;
    let intent = tap(g, Key::E, false).intent.unwrap();
    assert!(
        matches!(intent.inventory,Some(Shortcut::Inspect{id:i,revision:r}) if (i,r)==(id,revision))
    );
    let _ = g.open_inspection(&intent).unwrap();
    let _ = g.set_ui(ui(Focus::Control));
    let p = g.inspection().unwrap();
    assert_eq!(p.device.id, id);
    assert!(p.error.is_empty());
    let origin = p.device.origin;
    eprintln!("Opened device {id} revision {revision} at {origin:?}");
    d.idle();
}

pub(super) fn close(d: &mut Driver) {
    let out = d.key(Key::Escape, false, egui::Key::Escape);
    let _ = d.page.set_ui(&mut d.game, out.ui.unwrap());
    assert!(d.game.inspection().is_none());
}

pub(super) fn submit(d: &mut Driver, label: &str, change: model::Change) {
    let revision = d.game.inspection().unwrap().device.revision;
    d.process(label);
    let p = d.game.inspection().unwrap();
    assert_eq!(p.feedback, &Feedback::Sent(change.clone()));
    assert!(
        p.busy()
            && p.toggle_pump().is_none()
            && p.reverse_pump().is_none()
            && p.valve(0.75).is_none()
            && p.toggle_unit().is_none()
            && p.apply_thermal().is_none()
            && p.reload_thermal().is_none()
    );
    d.idle();
    assert!(!d
        .page
        .controls
        .hits
        .iter()
        .any(|h| matches!(h.0, Button::Process("应用热控设定" | "重读当前设置", _))));
    wait(&mut d.game, |g| !g.inspection().unwrap().busy());
    let p = d.game.inspection().unwrap();
    assert_eq!(p.feedback, &Feedback::Confirmed(change));
    assert!(p.device.revision > revision && p.error.is_empty());
    eprintln!(
        "Confirmed device {} revision {revision} -> {}",
        p.device.id, p.device.revision
    );
    after_edit(&mut d.game);
}

pub(super) fn expand(d: &mut Driver) {
    if d.page
        .controls
        .hits
        .iter()
        .any(|(button, rect)| *button == Button::Details && rect.height() < 18.)
    {
        let _ = d.key(Key::PageDown, false, egui::Key::PageDown);
        for _ in 0..32 {
            d.idle();
        }
    }
    let _ = d.click(&Button::Details);
    assert!(d.page.details);
    for _ in 0..4 {
        d.idle();
    }
    let _ = d.key(Key::PageDown, false, egui::Key::PageDown);
    for _ in 0..48 {
        d.idle();
    }
}

pub(super) fn run(
    variable: &str,
    name: &str,
    mut exercise: impl FnMut(&mut Driver, bool, &exa_client_runtime::settings::Paths) -> [u64; 3],
) {
    let value = std::env::var(variable).unwrap();
    let id = value.parse::<i64>().unwrap();
    assert!(id > 0 && id.to_string() == value);
    let target = Path::new(env!("CARGO_MANIFEST_DIR"))
        .parent()
        .unwrap()
        .parent()
        .unwrap()
        .join("target");
    let dir = target.join(format!("r10-{name}-{id}"));
    let live = dir.join("live");
    for p in [&target, &dir, &live] {
        assert!(p.symlink_metadata().unwrap().is_dir());
    }
    assert!(dir.join("ready").symlink_metadata().unwrap().is_file());
    let save = live.join("world3d.bin");
    assert!(
        save.symlink_metadata().unwrap().is_file()
            && fs::read(&save)
                .unwrap()
                .starts_with(b"DNG3D001\xdc\x00\x10\x1d")
    );
    fs::File::create_new(dir.join("started")).unwrap();
    let identity = live.join("operator.uuid");
    assert!(!identity.try_exists().unwrap());
    let start = Startup::resolve([] as [&str; 0], &live, Some(&live), |k| match k {
        "EXA_SAVE_PATH" => Some(save.clone().into_os_string()),
        "EXA_COLUMN_DESIGN_PATH" => Some(live.join("design.json").into_os_string()),
        _ => None,
    })
    .unwrap();
    let mut d = Driver::open(&[]);
    assert!(d.game.set_identity_path(identity.clone()));
    theme::fonts::install_for_test(&d.ctx).unwrap();
    for _ in 0..2 {
        let _ = d.game.menu_presented();
    }
    let mut previous = None;
    let mut receipt = None;
    for restart in [false, true] {
        let _ = d.game.start(&start, Launch::Sandbox).unwrap();
        let result = std::panic::catch_unwind(std::panic::AssertUnwindSafe(|| {
            wait(&mut d.game, |g| {
                let f = g.frame();
                f.flow == Flow::World && f.local_running && f.connected && f.world.body.grounded
            });
            let f = d.game.frame();
            assert_eq!(f.world.calendar.unwrap().0, GameMode::Sandbox);
            assert!(f.frontier_source.is_some() && f.frontier_source != previous);
            previous = f.frontier_source;
            let revision = exercise(&mut d, restart, &start.paths);
            let bytes = fs::read(&identity).unwrap();
            assert!(bytes.len() == 37 && bytes.ends_with(b"\n"));
            if let Some((old, first)) = &receipt {
                assert!(*old == revision && first == &bytes);
            } else {
                receipt = Some((revision, bytes));
            }
        }));
        let exit = restart || result.is_err();
        let _ = if exit {
            d.game.request_exit()
        } else {
            d.game.disconnect()
        };
        let end = Instant::now() + Duration::from_secs(45);
        loop {
            let _ = d.game.tick(0.);
            let f = d.game.frame();
            assert!(!f.local_error && Instant::now() < end);
            if !f.connected
                && !f.local_running
                && !f.shutdown_pending
                && f.flow == if exit { Flow::Exited } else { Flow::Home }
            {
                break;
            }
            thread::sleep(Duration::from_millis(10));
        }
        assert!(d.game.inspection().is_none());
        let _locks = ["world3d.bin.lock", "operator.uuid.lock"].map(|name| {
            let file = fs::File::open(live.join(name)).unwrap();
            assert_eq!(file.metadata().unwrap().len(), 0);
            file.try_lock().unwrap();
            file
        });
        eprintln!("Clean shutdown after restart={restart}, both locks available");
        if let Err(error) = result {
            std::panic::resume_unwind(error);
        }
    }
    use std::io::Write;
    let ([master, a, b], _) = receipt.unwrap();
    writeln!(
        fs::File::create_new(dir.join("reopened")).unwrap(),
        "{master} {a} {b}"
    )
    .unwrap();
}

pub(super) fn capture(g: &mut Controller) {
    if g.capture() == Capture::Free {
        let _ = press(g, input::Button::Left);
    }
    assert_eq!(g.capture(), Capture::Captured);
}

pub(super) fn slot(g: &Controller, kind: Kind) -> Option<u8> {
    g.frame()
        .world
        .inventory
        .slots
        .iter()
        .position(|e| e.as_ref().is_some_and(|v| v.item_id == kind.item_id()))
        .map(|i| i as u8)
}

pub(super) fn select(g: &mut Controller, kind: Kind) {
    let mut index = slot(g, kind).unwrap();
    if index >= 9 {
        let intent = tap(g, Key::Tab, false).intent.unwrap();
        assert_eq!(intent.command, input::Command::Open(Panel::Inventory));
        let _ = g.set_ui(controller::Ui {
            panel: Panel::Inventory,
            focus: Focus::Control,
            ..Default::default()
        });
        let inv = g.inventory().unwrap();
        let drag = inv.drag(Slot::Player(index)).unwrap();
        let action = inv.drop_on(drag, Slot::Player(8)).unwrap();
        assert_eq!(
            g.dispatch(g.frame().scope, Command::Inventory(action))
                .dispatch,
            Some(Ok(()))
        );
        wait(g, |g| slot(g, kind) == Some(8));
        let _ = g.set_ui(controller::Ui::default());
        index = 8;
    }
    capture(g);
    if g.frame().world.inventory.selected != index {
        assert_eq!(tap(g, Key::Digit(index + 1), false).dispatch, Some(Ok(())));
    }
    wait(g, |g| {
        g.industry()
            .is_some_and(|b| b.selected == Some(kind) && b.slot() == index)
    });
}
