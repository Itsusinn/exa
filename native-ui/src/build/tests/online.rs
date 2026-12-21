//! The local server allocates IPv4 loopback ports and verifies certificates. Keys, relative motion and pointer are virtual.
use super::*;
use exa_native_client::{
    input::{Button as Mouse, Event},
    Command, Flow,
};
use exa_protocol::GameMode;
use std::{
    thread,
    time::{Duration, Instant},
};

fn wait(game: &mut Controller, done: impl Fn(&Controller) -> bool) {
    let end = Instant::now() + Duration::from_secs(45);
    loop {
        let _ = game.tick(0.);
        if done(game) {
            return;
        }
        let f = game.frame();
        assert!(
            Instant::now() < end && !matches!(f.flow, Flow::Exited | Flow::Home),
            "{:?} {} {} {:?}",
            f.flow,
            f.status,
            f.world.container_error,
            game.industry()
        );
        thread::sleep(Duration::from_millis(10));
    }
}

fn capture(g: &mut Controller) {
    let _ = g.event(Event::Button(Mouse::Left, Edge::Press), false);
    let _ = g.event(Event::Button(Mouse::Left, Edge::Release), false);
    assert_eq!(g.capture(), Capture::Captured);
}

fn open(d: &mut Driver) {
    capture(&mut d.game);
    let b = tap(&mut d.game, Key::B, false);
    let ui = Specs::open(&d.game, &b).unwrap();
    let _ = d.game.set_ui(ui);
    assert_eq!(d.game.capture(), Capture::Free);
    assert!(Specs::open(&d.game, &b).is_none());
    d.idle();
}

fn aim(g: &mut Controller) {
    // Accept positions from production previews without assuming spawn facing or duplicating occupancy rules.
    for pitch in [-0.48_f32, -0.65, -0.85, -1.] {
        for i in 0..36 {
            let view = g.camera().unwrap().view;
            let yaw = i as f32 * std::f32::consts::TAU / 36.;
            let dx = f64::from(yaw - view.yaw) / 0.0025;
            let dy = f64::from(view.pitch - pitch) / 0.0025;
            let _ = g.event(Event::Motion { dx, dy }, false);
            if g.industry()
                .unwrap()
                .preview
                .is_some_and(|p| p.blocked.is_none())
            {
                return;
            }
        }
    }
    panic!("no valid tank position near spawn");
}

fn check_tower(d: &mut Driver) {
    let g = &mut d.game;
    let slot = g
        .frame()
        .world
        .inventory
        .slots
        .iter()
        .position(|v| {
            v.as_ref()
                .is_some_and(|item| item.item_id == Kind::Column.item_id())
        })
        .unwrap() as u8;
    assert!(slot < 9);
    let key = Key::Digit(slot + 1);
    let digit = |edge| Event::Key {
        physical: key,
        logical: key,
        edge,
        modifiers: Default::default(),
    };
    assert_eq!(g.event(digit(Edge::Press), false).dispatch, Some(Ok(())));
    let _ = g.event(digit(Edge::Release), false);
    wait(g, |g| {
        g.industry()
            .is_some_and(|b| b.selected == Some(Kind::Column))
    });
    let bag = g.frame().world.inventory.slots.clone();
    let j = tap(g, Key::J, false);
    let _ = g.open_design(&j).unwrap();
    let draft = ColumnDesign {
        diameter: 5,
        ..Default::default()
    };
    let edit = g.design().unwrap().edit(draft.clone()).unwrap();
    g.apply_design(edit).unwrap();
    let _ = g.set_ui(controller::Ui::default());
    open(d);
    assert!(d.hit(Button::Apply(None)).is_none());
    let path = d.paths.column_design.clone();
    fs::write(&path, r#"{"schema":1,"design":{"diameter":3,"thermo_revision":"butane-pentane-pr78-cp298-r1","spec":{"trays":6,"feed_tray":3,"feed_mol_s":1,"butane_fraction":0.5,"feed_temperature_k":330,"pressure_pa":400000,"reflux_ratio":2,"distillate_fraction":0.5}}}"#).unwrap();
    let old = d.click(Button::Import).import.unwrap();
    let leave = d.key(Key::Escape, false, egui::Key::Escape);
    let _ = d.game.set_ui(leave.ui.unwrap());
    open(d);
    let import = d.click(Button::Import).import.unwrap();
    let late = old.read(&d.paths).dispatch(&mut d.page, &mut d.game);
    assert!(matches!(late, Err(ImportError::Build(CommandError::Stale))));
    assert!(d.page.pending.is_some() && d.game.industry().unwrap().column.is_none());
    let paths = d.paths.clone();
    let reply = thread::spawn(move || import.read(&paths)).join().unwrap();
    reply.dispatch(&mut d.page, &mut d.game).unwrap();
    let design = ColumnDesign {
        diameter: 3,
        ..Default::default()
    };
    assert_eq!(d.game.industry().unwrap().column, Some(&design));
    d.idle();
    fs::write(path, b"{}").unwrap();
    let bad = d.click(Button::Import).import.unwrap().read(&d.paths);
    assert!(matches!(
        bad.dispatch(&mut d.page, &mut d.game),
        Err(ImportError::File(_))
    ));
    assert_eq!(d.game.industry().unwrap().column, Some(&design));
    d.idle();
    let request = d.click(Button::Apply(None)).request.unwrap();
    let ui = request.dispatch(&mut d.page, &mut d.game).unwrap();
    let _ = d.game.set_ui(ui);
    capture(&mut d.game);
    let j = tap(&mut d.game, Key::J, false);
    let _ = d.game.open_design(&j).unwrap();
    assert_eq!(d.game.design().unwrap().draft(), &draft);
    assert_eq!(d.game.frame().world.inventory.slots, bag);
    eprintln!("stale import rejected, B kept 3 m diameter, J draft kept 5 m, inventory unchanged");
    let _ = d.game.set_ui(controller::Ui::default());
}

#[test]
#[ignore = "requires isolated EXA_HOST_TEST_DIR and live IPv4 TLS QUIC sandbox"]
fn sandbox_tank_spec_and_placement() {
    assert!(std::env::var_os("EXA_HOST_TEST_DIR").is_some());
    let mut d = Driver::new("--singleplayer");
    let g = &mut d.game;
    let _ = g.menu_presented();
    let _ = g.menu_presented();
    wait(g, |g| {
        let f = g.frame();
        f.flow == Flow::World && f.local_running && f.connected && f.world.body.grounded
    });
    assert_eq!(g.frame().world.calendar.unwrap().0, GameMode::Sandbox);
    assert_eq!(
        g.dispatch(g.frame().scope, Command::Chat("/industry kit".into()))
            .dispatch,
        Some(Ok(()))
    );
    wait(g, |g| {
        g.industry()
            .is_some_and(|b| b.selected == Some(Kind::Tank) && b.quantity == 2)
    });
    let bag = g.frame().world.inventory.slots.clone();
    let revision = g.frame().world.inventory.revision;
    open(&mut d);
    let _ = d.click(Button::Step(0, 3));
    let cancel = d.key(Key::Escape, false, egui::Key::Escape);
    let _ = d.game.set_ui(cancel.ui.unwrap());
    assert_eq!(d.game.industry().unwrap().tank, Some(TankSize::default()));
    assert_eq!(d.game.frame().world.inventory.slots, bag);

    open(&mut d);
    let _ = d.click(Button::Step(0, 3));
    d.idle();
    let _ = d.click(Button::Step(1, 4));
    d.idle();
    let size = TankSize {
        diameter: 3,
        height: 4,
    };
    let stale = d.click(Button::Apply(Some(size))).request.unwrap();
    d.idle();
    assert_eq!(
        stale.dispatch(&mut d.page, &mut d.game),
        Err(CommandError::Stale)
    );
    let request = d.click(Button::Apply(Some(size))).request.unwrap();
    assert_eq!(d.game.industry().unwrap().tank, Some(TankSize::default()));
    let ui = request.dispatch(&mut d.page, &mut d.game).unwrap();
    let g = &mut d.game;
    let _ = g.set_ui(ui);
    capture(g);
    aim(g);
    let p = g.industry().unwrap().preview.unwrap();
    assert_eq!(
        (p.device.tank_size, p.device.axis, p.blocked),
        (Some(size), 0, None)
    );
    let capacity = industry::capacity_m3(size).unwrap();
    assert_eq!(industry::process_capacity_m3(&p.device), capacity);
    assert_eq!(g.frame().world.inventory.slots, bag);
    assert_eq!(g.frame().world.inventory.revision, revision);
    let mut hints = Hints::default();
    let hint = hints.update(g, Panel::None, Duration::ZERO).unwrap();
    assert!(!hint.invalid && hint.text.contains("右键建造") && hint.text.contains("3×4"));
    let place = g.event(Event::Button(Mouse::Right, Edge::Press), false);
    let _ = g.event(Event::Button(Mouse::Right, Edge::Release), false);
    assert_eq!(place.dispatch, Some(Ok(())));
    wait(g, |g| {
        g.industry().is_some_and(|b| b.quantity == 1)
            && g.frame()
                .world
                .terrain
                .equipment
                .values()
                .any(|v| v.origin == p.device.origin)
    });
    let built = g
        .frame()
        .world
        .terrain
        .equipment
        .values()
        .find(|v| v.origin == p.device.origin)
        .unwrap();
    assert_eq!(
        (built.kind, built.tank_size, built.axis),
        (Kind::Tank, Some(size), 0)
    );
    assert_eq!(industry::process_capacity_m3(built), capacity);
    assert_eq!(built.origin, p.device.origin);
    eprintln!(
        "authoritative tank #{} {:?} {:?} usable capacity {:.1} L, consumed one item",
        built.id,
        built.origin,
        size,
        capacity * 1000.
    );
    check_tower(&mut d);
    let _ = d.game.request_exit();
    wait(&mut d.game, |g| {
        g.frame().flow == Flow::Exited && !g.frame().shutdown_pending
    });
    assert!(!d.game.frame().local_error);
}
