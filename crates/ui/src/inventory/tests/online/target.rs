//! Real gameplay rays before opening a container or submitting an edit.
use super::{pages::capture, *};
use exa_client_runtime::industry::Harvest;
mod preview;

fn shift(d: &mut Driver, edge: Edge) {
    let key = Key::ShiftRight;
    let event = input::Event::Key {
        physical: key,
        logical: key,
        edge,
        modifiers: Default::default(),
    };
    let out = d.game.event(event, edge == Edge::Release);
    assert!(out.intent.is_none() && out.dispatch.is_none());
}

fn ground(d: &mut Driver) {
    let _ = d
        .game
        .event(input::Event::Motion { dx: 0., dy: 2000. }, false);
    let hit = d.game.block_hint().unwrap();
    assert_eq!(d.game.block_target(), Some(hit.cell));
    assert_eq!(hit.harvest, Some(Harvest::Available));
    let registry = d.game.frame().world.item_registry.as_ref().unwrap();
    let name = registry
        .display_name(registry.block_item_id(hit.block).unwrap())
        .to_owned();
    eprintln!("Ground target {:?}, block {}", hit.cell, hit.block);
    capture(d, "ground", &[&name, "可采集 ×1", "左键采集", "Shift 详情"]);
}

fn exit(d: &mut Driver) {
    let _ = d.game.request_exit();
    d.wait(|f| f.flow == Flow::Exited && !f.shutdown_pending && !f.local_running);
    assert!(d.game.block_hint().is_none() && !d.game.target_details_held());
}

#[test]
#[ignore = "requires a fresh EXA_HOST_TEST_DIR and two isolated QUIC connections"]
fn peers_observe_their_own_ray_and_modifier() {
    let dir = directory(true);
    let names = ["first", "second"];
    crate::pair::session(&dir, names, false, |starts| {
        let [mut a, mut b] = std::array::from_fn(|i| {
            let mut d = Driver::launch(
                starts[i].clone(),
                Some(dir.join(format!("{}.uuid", names[i]))),
            );
            d.wait(|f| f.connected && f.world.ready && f.world.body.grounded);
            assert!(!d.game.frame().local_running);
            let _ = d
                .game
                .event(input::Event::Button(Button::Left, Edge::Press), false);
            d
        });
        assert_ne!(
            a.game.frame().world.player_id,
            b.game.frame().world.player_id
        );
        let second = b.game.frame().world.player_id;
        a.wait(|f| f.world.actors.iter().any(|actor| actor.id == second));
        ground(&mut a);
        shift(&mut a, Edge::Press);
        ground(&mut b);
        capture(&mut a, "held", &["随身", "坐标"]);
        exit(&mut a);
        exit(&mut b);
    });
}

#[cfg(feature = "gpu")]
#[test]
#[ignore = "requires Vulkan hardware, CJK fonts and isolated survival loopback"]
fn survival_target_pixels() {
    let probe = pollster::block_on(crate::painter::Probe::isolated("targets")).unwrap();
    let mut d = Driver::new(true);
    d.recording = Some(Box::new(Recording {
        probe,
        frame: Default::default(),
        captures: 0,
    }));
    theme::fonts::install_for_test(&d.ctx).unwrap();
    d.wait(|f| f.local_running && f.world.ready && f.world.body.grounded);
    let inventory = d.game.frame().world.inventory.clone();
    let [x, y, z] = d.aim_chest();
    let coord = format!("坐标 {x}, {y}, {z}");
    assert_eq!(d.game.block_hint().unwrap().cell, [x, y, z]);
    d.pixels = [1280, 800];
    capture(
        &mut d,
        "chest",
        &[
            "箱子",
            "取空后可拆回 ×1",
            "24 格 · 按住 Shift 预览",
            "E 打开",
        ],
    );
    shift(&mut d, Edge::Press);
    d.scale = 1.875;
    capture(
        &mut d,
        "expanded",
        &["箱子", "随身", &coord, "E 打开", "保持瞄准以预览"],
    );
    thread::sleep(Duration::from_millis(310));
    let _ = d.game.tick(0.);
    capture(&mut d, "request", &["请求预览中", &coord, "E 打开"]);
    d.wait(|f| f.world.container.is_some());
    capture(&mut d, "empty", &["空 · 0/24 格", &coord, "E 打开"]);
    d.pixels = [430, 370];
    d.scale = 1.25;
    capture(
        &mut d,
        "narrow",
        &["箱子", "空 · 0/24 格", &coord, "E 打开", "F1 收起", "晴"],
    );
    shift(&mut d, Edge::Release);
    ground(&mut d);
    d.recording = None;
    let _ = d
        .game
        .event(input::Event::Motion { dx: 0., dy: -2000. }, false);
    assert!(d.game.block_hint().is_none());
    let out = d.render(vec![], |full| {
        assert!(!full.shapes.iter().any(|s| matches!(&s.shape, egui::Shape::Text(t)
            if ["Shift 详情", "坐标", "左键采集", "E 打开"].iter().any(|label| t.galley.text().contains(label)))));
    });
    assert!(!out.consumed && out.request.is_none());
    assert!(d.game.frame().world.container.is_none());
    assert_eq!(d.game.frame().world.inventory, inventory);
    shift(&mut d, Edge::Press);
    let _ = d.game.focus(false);
    let _ = d.game.focus(true);
    assert!(!d.game.target_details_held() && d.game.block_hint().is_none());
    exit(&mut d);
}

#[cfg(feature = "gpu")]
#[test]
#[ignore = "requires Vulkan hardware, CJK fonts and isolated survival loopback"]
fn zombie_target_pixels() {
    use exa_client_runtime::industry::ActorHint;
    let probe = pollster::block_on(crate::painter::Probe::isolated("zombies")).unwrap();
    let mut d = Driver::new(true);
    d.recording = Some(Box::new(Recording {
        probe,
        frame: Default::default(),
        captures: 0,
    }));
    theme::fonts::install_for_test(&d.ctx).unwrap();
    d.wait(|f| f.local_running && f.world.ready && f.world.body.grounded);
    super::aid::approach(&mut d);
    d.wait(|f| f.world.body.grounded);
    let m = d.game.frame().world;
    let [x, y, z] = m.body.position;
    let enemy = m
        .actors
        .iter()
        .filter(|a| a.kind == 1 && a.hp > 0)
        .min_by_key(|a| (a.position[0] - x).hypot(a.position[2] - z).to_bits())
        .unwrap();
    let (id, full, max_hp) = (enemy.id, enemy.hp, enemy.max_hp);
    let [dx, dy, dz] = [
        enemy.position[0] - x,
        enemy.position[1] - y - 0.58,
        enemy.position[2] - z,
    ];
    let view = d.game.camera().unwrap().view;
    let _ = d.game.event(
        input::Event::Motion {
            dx: f64::from(dx.atan2(-dz) - view.yaw) / 0.0025,
            dy: f64::from(view.pitch - dy.atan2(dx.hypot(dz))) / 0.0025,
        },
        false,
    );
    let reading = |d: &Driver, expected| {
        let hit = d.game.crosshair().unwrap();
        let Some(ActorHint::Zombie {
            hp,
            max_hp: max,
            distance,
        }) = hit.actor
        else {
            panic!("Missing live target {hit:?}")
        };
        assert_eq!((hp, max), (expected, max_hp));
        assert!(hit.target.is_none() && hit.gather.is_none());
        assert!((0.0..=exa_protocol::BLOCK_REACH).contains(&distance));
        eprintln!("Zombie {hp}/{max} at {distance:.2} m");
        format!("距目标表面 {distance:.2} 米")
    };
    assert_eq!(full, max_hp);
    reading(&d, full);
    d.pixels = [1280, 800];
    capture(
        &mut d,
        "full",
        &["丧尸", &format!("{full}/{max_hp}"), "F 近战", "Shift 详情"],
    );
    for edge in [Edge::Press, Edge::Release] {
        super::aid::button(&mut d, Key::F, edge);
    }
    let _ = d.game.tick(1. / 30.);
    d.wait(|f| f.world.actors.iter().any(|a| a.id == id && a.hp < full));
    let hp = d
        .game
        .frame()
        .world
        .actors
        .iter()
        .find(|a| a.id == id)
        .unwrap()
        .hp;
    assert!(hp > 0);
    let detail = reading(&d, hp);
    shift(&mut d, Edge::Press);
    let labels = ["丧尸", &format!("{hp}/{max_hp}"), &detail, "F 近战"];
    d.scale = 1.875;
    capture(&mut d, "hurt", &labels);
    d.pixels = [430, 370];
    d.scale = 1.25;
    capture(&mut d, "narrow", &labels);
    shift(&mut d, Edge::Release);
    capture(&mut d, "compact", &["丧尸", "Shift 详情", "F 近战"]);
    let _ = d
        .game
        .event(input::Event::Motion { dx: 0., dy: -2000. }, false);
    assert!(d.game.crosshair().unwrap().actor.is_none());
    let out = d.render(vec![], |full| {
        assert!(!full.shapes.iter().any(|shape| matches!(&shape.shape,
            egui::Shape::Text(t) if ["丧尸", "F 近战", "距目标表面", labels[1]].contains(&t.galley.text())
        )));
    });
    d.apply(out);
    capture(&mut d, "away", &["HP "]);
    let _ = d.game.event(
        input::Event::Motion {
            dx: 0.,
            dy: f64::from(d.game.camera().unwrap().view.pitch - dy.atan2(dx.hypot(dz))) / 0.0025,
        },
        false,
    );
    reading(&d, hp);
    shift(&mut d, Edge::Press);
    let _ = d.game.focus(false);
    assert!(d.game.crosshair().is_none() && !d.game.target_details_held());
    let _ = d.game.focus(true);
    assert!(d.game.crosshair().is_none());
    let _ = d
        .game
        .event(input::Event::Button(Button::Left, Edge::Press), false);
    reading(&d, hp);
    shift(&mut d, Edge::Press);
    let _ = d.game.disconnect();
    assert!(d.game.crosshair().is_none());
    d.wait(|f| f.flow == Flow::Home && !f.local_running && !f.shutdown_pending);
    let _ = d
        .game
        .start(&d.start, exa_client_runtime::settings::Mode::Survival)
        .unwrap();
    d.wait(|f| f.local_running && f.world.ready);
    assert!(d.game.crosshair().is_none() && !d.game.target_details_held());
    exit(&mut d);
    assert!(d.game.crosshair().is_none());
}
