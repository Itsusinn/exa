//! Validate actual body panel text and pointer targets after an authoritative injury.
use super::*;
use exa_native_client::{input::Capture, settings::Mode as Launch};
use exa_protocol::NeedsView;

fn needs<'a>(f: &Frame<'a>) -> &'a NeedsView {
    &f.world.survival.as_ref().unwrap().needs
}

fn unlocked(d: &Driver) {
    let root = d.start.paths.world(true).parent().unwrap();
    let _locks = ["world.bin.lock", "id.uuid.lock"].map(|name| {
        let file = fs::File::open(root.join(name)).unwrap();
        assert_eq!(file.metadata().unwrap().len(), 0);
        file.try_lock().unwrap();
        file
    });
}

fn button(d: &mut Driver, key: Key, edge: Edge) {
    let out = d.game.event(
        input::Event::Key {
            physical: key,
            logical: key,
            edge,
            modifiers: Default::default(),
        },
        false,
    );
    assert!(out.intent.is_none() && out.dispatch.is_none());
}

fn acquire(d: &mut Driver) {
    assert_eq!(d.game.capture(), Capture::Free);
    for edge in [Edge::Press, Edge::Release] {
        let _ = d
            .game
            .event(input::Event::Button(Button::Left, edge), false);
    }
    assert_eq!(d.game.capture(), Capture::Captured);
}

fn encounter(d: &mut Driver) {
    acquire(d);
    let deadline = Instant::now() + Duration::from_secs(20);
    loop {
        let f = d.game.frame();
        assert!(
            Instant::now() < deadline && f.world.hp > 0,
            "Contact timeout"
        );
        if f.world.hp < 100 {
            break;
        }
        let feet = f.world.body.position;
        let [x, _, z] = f
            .world
            .actors
            .iter()
            .filter(|a| a.kind == 1 && a.hp > 0)
            .map(|a| std::array::from_fn(|i| a.position[i] - feet[i]))
            .min_by(|a: &[f32; 3], b| {
                let distance = |p: &[f32; 3]| p[0].hypot(p[2]).hypot(p[1]);
                distance(a).total_cmp(&distance(b))
            })
            .expect("No live enemy");
        let camera = d.game.camera().unwrap();
        let _ = d.game.event(
            input::Event::Motion {
                dx: f64::from(x.atan2(-z) - camera.view.yaw) / 0.0025,
                dy: f64::from(camera.view.pitch) / 0.0025,
            },
            false,
        );
        let edge = if x.hypot(z) > 1.5 {
            Edge::Press
        } else {
            Edge::Release
        };
        for key in [Key::W, Key::Space] {
            button(d, key, edge);
        }
        let _ = d.game.tick(1. / 30.);
        thread::sleep(Duration::from_millis(33));
    }
    for key in [Key::W, Key::Space] {
        button(d, key, Edge::Release);
    }
    let scope = d.game.frame().scope;
    assert_eq!(
        d.game
            .dispatch(scope, Command::Chat("/spawn".into()))
            .dispatch,
        Some(Ok(()))
    );
    d.wait(|f| {
        f.world.authoritative_body().grounded
            && needs(f).near_spawn
            && f.world.log.iter().any(|l| l.text.contains("已返回出生点"))
    });
    let wounds = needs(&d.game.frame()).wounds;
    assert_eq!(wounds.iter().filter(|w| w.damage != 0).count(), 1);
    assert_eq!((wounds[4].damage, wounds[4].bleeding), (16, 1));
}

#[track_caller]
fn visible(d: &mut Driver, prefix: &str) -> Rect {
    let mut boxes = Vec::new();
    let out = d.render(vec![], |full| {
        for shape in &full.shapes {
            let egui::Shape::Text(t) = &shape.shape else {
                continue;
            };
            if t.galley.text().starts_with(prefix) {
                let rect = t.galley.rect.translate(t.pos.to_vec2());
                if !t.galley.elided && rect.is_positive() && shape.clip_rect.contains_rect(rect) {
                    boxes.push(rect);
                }
            }
        }
    });
    d.apply(out);
    assert_eq!(boxes.len(), 1, "Expected one fully visible label");
    boxes[0]
}

#[track_caller]
fn click(d: &mut Driver, prefix: &str) {
    let point = visible(d, prefix).center();
    let hover = d.send(vec![Event::PointerMoved(point)]);
    d.apply(hover);
    assert_eq!(visible(d, prefix).center(), point);
    let down = d.pointer(point, Primary, true);
    assert!(down.request.is_none() && down.ui.is_none());
    assert!(visible(d, prefix).contains(point));
    let up = d.pointer(point, Primary, false);
    assert!(up.consumed && up.cue.is_some());
    d.apply(up);
    d.idle();
}

fn receipt(d: &mut Driver, id: u64, revision: u64, expected: &str) {
    d.wait(|f| needs(f).request_id >= id);
    let f = d.game.frame();
    let n = needs(&f);
    assert_eq!(n.request_id, id);
    assert!(n.feedback.starts_with(expected), "Unexpected receipt {id}");
    assert_eq!(f.world.inventory.revision, revision);
    eprintln!("Receipt {id}, inventory revision {revision}");
    d.idle();
}

#[test]
#[ignore = "Exclusive TLS loopback, fresh EXA_HOST_TEST_DIR and system Chinese fonts"]
fn natural_bandage_and_reopen() {
    let mut d = Driver::new(true);
    theme::fonts::install_windows(&d.ctx).unwrap();
    d.pixels = [1280, 800];
    d.scale = 1.25;
    d.wait(|f| f.world.ready && f.world.body.grounded && f.world.terrain.blocks.len() == 392);
    let old = d.game.frame().frontier_source.unwrap();
    let identity = d.start.paths.world(true).with_file_name("id");
    let original = fs::read(&identity).unwrap();
    let mut bag = d.game.frame().world.inventory.slots.clone();
    assert_eq!(bag[8].as_ref().unwrap().quantity, 2);
    encounter(&mut d);
    d.key(Key::Tab);
    click(&mut d, "身体  B");
    assert_eq!(d.panel, Panel::Body);
    visible(&mut d, "身体状况");
    visible(&mut d, "绷带 ×2");
    for part in ["头部", "躯干", "左臂", "右臂", "左腿", "右腿"] {
        visible(&mut d, &format!("{part}    损伤"));
    }
    click(&mut d, "左腿    损伤 16 / 100\n流血 1 级");
    click(&mut d, "包扎左腿  Enter");
    receipt(&mut d, 1, 0, "原地包扎中");
    visible(&mut d, "正在包扎左腿");
    click(&mut d, "取消包扎  Enter");
    receipt(&mut d, 2, 0, "已取消包扎");
    assert!(needs(&d.game.frame()).dressing.is_none());
    d.key(Key::Enter);
    receipt(&mut d, 3, 0, "原地包扎中");
    d.key(Key::Tab);
    acquire(&mut d);
    button(&mut d, Key::Space, Edge::Press);
    let _ = d.game.tick(1. / 30.);
    button(&mut d, Key::Space, Edge::Release);
    d.wait(|f| !f.world.authoritative_body().grounded);
    d.wait(|f| f.world.authoritative_body().grounded && needs(f).dressing.is_none());
    receipt(&mut d, 3, 0, "移动打断包扎");
    assert!(bag == d.game.frame().world.inventory.slots);
    d.key(Key::Tab);
    d.key(Key::B);
    d.key(Key::Arrow(Direction::Up));
    assert_eq!(
        d.game.inventory().unwrap().body().unwrap().selected,
        BodyPart::LeftLeg
    );
    d.key(Key::Enter);
    receipt(&mut d, 4, 0, "原地包扎中");
    d.wait(|f| {
        needs(f)
            .dressing
            .is_some_and(|v| v.action_id == 4 && v.remaining <= 75)
    });
    visible(&mut d, "正在包扎左腿");
    visible(&mut d, "取消包扎  Enter");
    d.wait(|f| needs(f).dressing.is_none());
    receipt(&mut d, 4, 1, "已止血");
    bag[8].as_mut().unwrap().quantity -= 1;
    assert!(bag == d.game.frame().world.inventory.slots);
    visible(&mut d, "左腿    损伤 16 / 100\n已包扎");
    click(&mut d, "开始短休");
    receipt(&mut d, 5, 1, "移动、攻击");
    let hp = d.game.frame().world.hp;
    d.wait(|f| needs(f).wounds[4].damage == 12);
    click(&mut d, "结束短休");
    receipt(&mut d, 6, 1, "已结束短休");
    let healed = needs(&d.game.frame()).wounds;
    assert!(healed[4].bandaged && healed[4].bleeding == 0);
    d.key(Key::Tab);
    let _ = d.game.disconnect();
    d.wait(|f| f.flow == Flow::Home && !f.local_running && !f.shutdown_pending);
    unlocked(&d);
    let _ = d.game.start(&d.start, Launch::Survival).unwrap();
    d.wait(|f| f.world.ready && f.world.body.grounded);
    let f = d.game.frame();
    assert!(f.frontier_source.is_some_and(|s| s != old));
    assert!(fs::read(&identity).unwrap() == original);
    assert_eq!(f.world.hp, hp + 1);
    assert_eq!(needs(&f).wounds, healed);
    assert_eq!(needs(&f).request_id, 0);
    assert!(needs(&f).rest.is_none() && needs(&f).dressing.is_none());
    assert!(bag == f.world.inventory.slots);
    assert_eq!(f.world.inventory.revision, 0);
    d.key(Key::Tab);
    d.key(Key::B);
    visible(&mut d, "左腿    损伤 12 / 100\n已包扎");
    visible(&mut d, "绷带 ×1");
    let _ = d.game.request_exit();
    d.wait(|f| f.flow == Flow::Exited && !f.local_running && !f.shutdown_pending);
    assert!(!d.game.frame().local_error);
    unlocked(&d);
}
