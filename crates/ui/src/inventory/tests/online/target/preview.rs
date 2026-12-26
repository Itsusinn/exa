//! Private, read-only access and transitions to normal inventory commands.
use super::*;
use exa_client_runtime::{
    input::Capture,
    inventory::{Click, Preview},
    Command,
};

fn read_only(d: &Driver, count: usize) {
    assert_eq!(d.game.capture(), Capture::Captured);
    assert_eq!(d.panel, Panel::None);
    let Some(Preview::Contents { used, .. }) = d.game.container_preview() else {
        panic!("Missing confirmed preview");
    };
    assert_eq!(used, count);
    let items = d.game.inventory().unwrap();
    assert!(items.chest().is_none() && items.storage().is_none() && items.close().is_none());
    assert!(items.click(Stored(0), Click::Quick).is_none());
}

fn takeover(d: &mut Driver) {
    d.key(Key::E);
    assert_eq!(d.panel, Panel::RequestingChest);
    assert!(d.game.container_preview().is_none());
    assert!(d.game.inventory().unwrap().container().is_none());
    d.wait(|f| f.world.container.is_some());
    d.idle();
    assert_eq!(d.panel, Panel::Chest);
}

#[test]
#[ignore = "requires an isolated local authority and virtual input"]
fn preview_yields_to_edit_and_inventory() {
    let mut d = Driver::new(true);
    d.wait(|f| f.world.ready && f.world.body.grounded);
    let pos = d.aim_chest();
    let before = d.game.frame().world.inventory.clone();
    let started = Instant::now();
    d.wait(|f| {
        assert!(f.world.container.is_none());
        started.elapsed() >= Duration::from_millis(400)
    });
    shift(&mut d, Edge::Press);
    assert_eq!(d.game.container_preview(), Some(Preview::Aiming));
    let _ = d
        .game
        .event(input::Event::Motion { dx: 0., dy: -2000. }, false);
    assert!(d.game.container_preview().is_none());
    d.aim_at(pos);
    assert_eq!(d.game.container_preview(), Some(Preview::Aiming));
    d.wait(|f| f.world.container.is_some());
    read_only(&d, 0);
    assert_eq!(d.game.frame().world.inventory, before);
    takeover(&mut d);
    d.modifiers.shift = true;
    d.choose(Control::Cell(Player(8)), Primary);
    d.wait(|f| {
        f.world
            .container
            .as_ref()
            .is_some_and(|c| c.items.len() == 1)
    });
    d.modifiers.shift = false;
    d.key(Key::Escape);
    assert_eq!(d.aim_chest(), pos);
    shift(&mut d, Edge::Press);
    d.wait(|f| f.world.container.is_some());
    read_only(&d, 1);
    assert_eq!(
        d.game
            .event(input::Event::Button(Button::Left, Edge::Press), false)
            .dispatch,
        Some(Ok(()))
    );
    assert!(d.game.container_preview().is_none());
    d.wait(|f| !f.world.container_error.is_empty());
    assert_eq!(d.game.frame().world.container_error, "请先取空容器再破坏。");
    shift(&mut d, Edge::Release);
    shift(&mut d, Edge::Press);
    d.wait(|f| f.world.container.is_some());
    read_only(&d, 1);
    d.key(Key::Tab);
    assert_eq!(d.panel, Panel::Inventory);
    assert!(d.game.container_preview().is_none() && d.game.frame().world.container.is_none());
    d.key(Key::Escape);
    d.aim_chest();
    shift(&mut d, Edge::Press);
    d.wait(|f| f.world.container.is_some());
    let _ = d.game.focus(false);
    let _ = d.game.focus(true);
    assert!(d.game.container_preview().is_none() && !d.game.target_details_held());
    d.aim_chest();
    shift(&mut d, Edge::Press);
    thread::sleep(Duration::from_millis(310));
    let _ = d.game.tick(0.);
    assert_eq!(d.game.container_preview(), Some(Preview::Requesting));
    takeover(&mut d);
    d.modifiers.shift = true;
    d.choose(Control::Cell(Stored(0)), Primary);
    d.wait(|f| {
        f.world
            .container
            .as_ref()
            .is_some_and(|c| c.items.is_empty())
    });
    d.modifiers.shift = false;
    d.key(Key::Escape);
    d.aim_chest();
    shift(&mut d, Edge::Press);
    d.wait(|f| f.world.container.is_some());
    read_only(&d, 0);
    let _ = d.game.disconnect();
    assert!(d.game.container_preview().is_none());
    d.wait(|f| f.flow == Flow::Home && !f.local_running && !f.shutdown_pending);
    let _ = d
        .game
        .start(&d.start, exa_client_runtime::settings::Mode::Survival)
        .unwrap();
    d.wait(|f| f.local_running && f.world.ready);
    assert!(d.game.container_preview().is_none() && d.game.frame().world.container.is_none());
    exit(&mut d);
}

#[test]
#[ignore = "requires an isolated local sandbox and virtual input"]
fn descending_does_not_request_access() {
    let dir = directory(true);
    let start = Startup::resolve(["--singleplayer"], &dir, Some(&dir), |key| {
        (key == "EXA_SAVE_PATH").then(|| dir.join("world.bin").into_os_string())
    })
    .unwrap();
    let mut d = Driver::launch(start, Some(dir.join("id")));
    d.wait(|f| f.local_running && f.world.ready && f.world.body.grounded);
    assert_eq!(
        d.game
            .dispatch(d.game.frame().scope, Command::Chat("/fly".into()))
            .dispatch,
        Some(Ok(()))
    );
    d.wait(|f| f.world.flying);
    let pos = d.aim_chest();
    shift(&mut d, Edge::Press);
    let _ = d.game.tick(1. / 30.);
    assert!(d.game.frame().world.pending.back().unwrap().1.descend);
    let start = Instant::now();
    d.wait(|f| {
        assert!(f.world.flying && f.world.container.is_none());
        start.elapsed() >= Duration::from_millis(450)
    });
    assert_eq!(d.game.block_hint().unwrap().cell, pos);
    assert!(d.game.container_preview().is_none());
    capture(&mut d, "flight", &["24 格 · 飞行中 Shift 下降", "坐标"]);
    exit(&mut d);
}

#[test]
#[ignore = "requires a fresh EXA_HOST_TEST_DIR and two isolated QUIC connections"]
fn cabinet_preview_tracks_another_players_quick_transfer() {
    let dir = directory(true);
    let names = ["watcher", "looter"];
    let pos = [923, 36, -1435];
    crate::pair::session(&dir, names, false, |starts| {
        let [mut a, mut b] = std::array::from_fn(|i| {
            let mut d = Driver::launch(
                starts[i].clone(),
                Some(dir.join(format!("{}.uuid", names[i]))),
            );
            d.wait(|f| f.connected && f.world.ready && f.world.body.grounded);
            let z = [-1435.5, -1436.5][i];
            let command = Command::Chat(format!("/tp 925.5 36 {z}"));
            assert_eq!(
                d.game.dispatch(d.game.frame().scope, command).dispatch,
                Some(Ok(()))
            );
            d.wait(|f| {
                f.world.body.position[0] == 925.5
                    && f.world.body.grounded
                    && exa_protocol::container_block(f.world.terrain.get(pos))
            });
            let _ = d
                .game
                .event(input::Event::Button(Button::Left, Edge::Press), false);
            d.aim_at(pos);
            assert_eq!(d.game.block_hint().unwrap().cell, pos);
            d
        });
        shift(&mut a, Edge::Press);
        a.wait(|f| f.world.container.is_some());
        read_only(&a, 1);
        let stack = a.game.frame().world.container.as_ref().unwrap().items[0].clone();
        assert_eq!(stack.item_id, BANDAGE);
        capture(
            &mut a,
            "cabinet",
            &["医疗柜", "1/24 格", &format!("绷带 ×{}", stack.quantity)],
        );
        // Turn to the chest across the room and back without releasing Shift.
        for next in [[926, 36, -1435], pos] {
            a.aim_at(next);
            assert_eq!(a.game.block_hint().unwrap().cell, next);
            assert_eq!(a.game.container_preview(), Some(Preview::Aiming));
            assert!(a.game.frame().world.container.is_none());
            a.wait(|f| {
                f.world
                    .container
                    .as_ref()
                    .is_some_and(|c| c.position == next)
            });
            read_only(&a, 1);
        }
        assert!(b.game.frame().world.container.is_none());
        let before = a.game.frame().world.inventory.clone();
        takeover(&mut b);
        b.modifiers.shift = true;
        b.choose(Control::Cell(Stored(0)), Primary);
        b.wait(|f| f.world.inventory.slots[0].as_ref() == Some(&stack));
        a.wait(|f| {
            f.world
                .container
                .as_ref()
                .is_some_and(|c| c.items.is_empty())
        });
        read_only(&a, 0);
        capture(&mut a, "emptied", &["医疗柜", "空 · 0/24 格"]);
        assert_eq!(a.game.frame().world.inventory, before);
        b.idle();
        b.choose(Control::Cell(Player(0)), Primary);
        a.wait(|f| f.world.container.as_ref().is_some_and(|c| c.revision >= 2));
        read_only(&a, 1);
        takeover(&mut a);
        a.modifiers.shift = true;
        b.wait(|f| f.world.container.as_ref().is_some_and(|c| c.revision >= 2));
        b.idle();
        for d in [&mut a, &mut b] {
            d.choose(Control::Cell(Stored(0)), Primary);
        }
        let mut wins = 0;
        for d in [&mut a, &mut b] {
            d.wait(|f| f.world.inventory.slots[0].is_some() || !f.world.container_error.is_empty());
            let m = d.game.frame().world;
            if m.inventory.slots[0].as_ref() == Some(&stack) {
                wins += 1;
            } else {
                assert!(m.container_error.contains("变化"));
            }
            assert!(m.container.as_ref().unwrap().items.is_empty());
        }
        assert_eq!(wins, 1);
        exit(&mut a);
        exit(&mut b);
    });
}

#[cfg(feature = "gpu")]
#[test]
#[ignore = "requires Vulkan hardware, CJK fonts and isolated survival loopback"]
fn filled_preview_pixels() {
    let probe = pollster::block_on(crate::painter::Probe::isolated("preview")).unwrap();
    let mut d = Driver::new(true);
    d.recording = Some(Box::new(Recording {
        probe,
        frame: Default::default(),
        captures: 0,
    }));
    theme::fonts::install_for_test(&d.ctx).unwrap();
    d.wait(|f| f.local_running && f.world.ready && f.world.body.grounded);
    let pos = d.open_chest();
    d.modifiers.shift = true;
    for slot in [2, 8, 1] {
        d.choose(Control::Cell(Player(slot)), Primary);
        d.wait(|f| f.world.inventory.slots[slot as usize].is_none());
        d.idle();
    }
    d.modifiers.shift = false;
    d.key(Key::Escape);
    assert_eq!(d.aim_chest(), pos);
    shift(&mut d, Edge::Press);
    d.wait(|f| f.world.container.is_some());
    read_only(&d, 3);
    for (label, pixels, scale) in [
        ("wide", [1280, 800], 1.),
        ("scaled", [1280, 800], 1.875),
        ("narrow", [430, 370], 1.25),
    ] {
        d.pixels = pixels;
        d.scale = scale;
        capture(
            &mut d,
            label,
            &["箱子", "3/24 格 · 饮用水 ×2 · 还有 2 项", "坐标", "E 打开"],
        );
    }
    shift(&mut d, Edge::Release);
    assert!(d.game.container_preview().is_none());
    capture(&mut d, "released", &["按住 Shift 预览", "E 打开"]);
    exit(&mut d);
}
