//! Real gameplay rays before opening a container or submitting an edit.
use super::{pages::capture, *};
use exa_native_client::industry::Harvest;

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
        &["箱子", "取空后可拆回 ×1", "Shift 详情", "E 打开"],
    );
    shift(&mut d, Edge::Press);
    d.scale = 1.875;
    capture(&mut d, "expanded", &["箱子", "随身", &coord, "E 打开"]);
    d.pixels = [430, 370];
    d.scale = 1.25;
    capture(
        &mut d,
        "narrow",
        &["箱子", &coord, "E 打开", "F1 收起", "晴"],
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
