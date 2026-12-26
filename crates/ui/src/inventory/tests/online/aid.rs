//! Validate actual body panel text and pointer targets after an authoritative injury.
use super::*;
use exa_client_runtime::{input::Capture, settings::Mode as Launch};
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

pub(super) fn button(d: &mut Driver, key: Key, edge: Edge) {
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

pub(super) fn approach(d: &mut Driver) {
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
}

fn encounter(d: &mut Driver) {
    approach(d);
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
fn group<const N: usize>(d: &mut Driver, prefixes: [&str; N]) -> [Rect; N] {
    let mut boxes = [None; N];
    let mut duplicates = [false; N];
    let out = d.render(vec![], |full| {
        for shape in &full.shapes {
            let egui::Shape::Text(t) = &shape.shape else {
                continue;
            };
            let rect = t.galley.rect.translate(t.pos.to_vec2());
            if !t.galley.elided && rect.is_positive() && shape.clip_rect.contains_rect(rect) {
                for (i, prefix) in prefixes.iter().enumerate() {
                    if t.galley.text().starts_with(prefix) {
                        duplicates[i] |= boxes[i].replace(rect).is_some();
                    }
                }
            }
        }
    });
    d.apply(out);
    assert!(!duplicates.contains(&true), "Duplicate care label");
    std::array::from_fn(|i| {
        boxes[i].unwrap_or_else(|| panic!("Missing care label at index {i}: {:?}", prefixes[i]))
    })
}

#[track_caller]
fn visible(d: &mut Driver, prefix: &str) -> Rect {
    group(d, [prefix])[0]
}

#[track_caller]
fn pair(d: &mut Driver, labels: [&str; 4]) {
    let first = group(d, labels);
    let next = group(d, labels);
    assert_eq!(first, next, "Care labels moved between successive layouts");
    #[cfg(feature = "gpu")]
    if let Some(rec) = &mut d.recording {
        rec.verify(&d.ctx, d.pixels, labels, next);
    }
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
    route(Driver::new(true));
}

fn route(mut d: Driver) {
    theme::fonts::install_for_test(&d.ctx).unwrap();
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
    click(&mut d, "状态  B");
    assert_eq!(d.panel, Panel::Body);
    visible(&mut d, "身体状况");
    visible(&mut d, "绷带 ×2");
    for part in ["头部", "躯干", "左臂", "右臂", "左腿", "右腿"] {
        visible(&mut d, &format!("{part}    损伤"));
    }
    click(&mut d, "左腿    损伤 16 / 100\n流血 1 级");
    let cut = "左腿    损伤 16 / 100\n流血 1 级";
    let two = "绷带 ×2    优先使用随身第 9 格";
    let one = "绷带 ×1    优先使用随身第 9 格";
    let healed = "左腿    损伤 12 / 100\n已包扎";
    pair(&mut d, ["身体状况", cut, two, "包扎左腿  Enter"]);
    click(&mut d, "包扎左腿  Enter");
    receipt(&mut d, 1, 0, "原地包扎中");
    visible(&mut d, "正在包扎左腿");
    click(&mut d, "取消包扎  Enter");
    receipt(&mut d, 2, 0, "已取消包扎");
    pair(&mut d, ["身体状况", cut, two, "行动 #2  已取消包扎"]);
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
    pair(&mut d, ["身体状况", cut, two, "行动 #3  移动打断包扎"]);
    d.key(Key::Enter);
    receipt(&mut d, 4, 0, "原地包扎中");
    d.wait(|f| {
        needs(f)
            .dressing
            .is_some_and(|v| v.action_id == 4 && v.remaining <= 75)
    });
    pair(&mut d, ["身体状况", cut, "正在包扎左腿", "取消包扎  Enter"]);
    d.wait(|f| needs(f).dressing.is_none());
    receipt(&mut d, 4, 1, "已止血");
    bag[8].as_mut().unwrap().quantity -= 1;
    assert!(bag == d.game.frame().world.inventory.slots);
    pair(
        &mut d,
        [
            "身体状况",
            "左腿    损伤 16 / 100\n已包扎",
            one,
            "行动 #4  已止血",
        ],
    );
    click(&mut d, "开始短休");
    receipt(&mut d, 5, 1, "移动、攻击");
    let hp = d.game.frame().world.hp;
    d.wait(|f| needs(f).wounds[4].damage == 12);
    click(&mut d, "结束短休");
    receipt(&mut d, 6, 1, "已结束短休");
    pair(&mut d, ["身体状况", healed, one, "行动 #6  已结束短休"]);
    let wounds = needs(&d.game.frame()).wounds;
    assert!(wounds[4].bandaged && wounds[4].bleeding == 0);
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
    assert_eq!(needs(&f).wounds, wounds);
    assert_eq!(needs(&f).request_id, 0);
    assert!(needs(&f).rest.is_none() && needs(&f).dressing.is_none());
    assert!(bag == f.world.inventory.slots);
    assert_eq!(f.world.inventory.revision, 0);
    d.key(Key::Tab);
    d.key(Key::B);
    pair(&mut d, ["身体状况", healed, one, "开始短休"]);
    let _ = d.game.request_exit();
    d.wait(|f| f.flow == Flow::Exited && !f.local_running && !f.shutdown_pending);
    assert!(!d.game.frame().local_error);
    unlocked(&d);
    #[cfg(feature = "gpu")]
    if let Some(rec) = d.recording {
        assert_eq!(rec.captures, 7);
        rec.frame.drop_without_applying_deltas();
    }
}

#[cfg(feature = "gpu")]
#[test]
#[ignore = "Exclusive survival loopback and isolated Vulkan hardware with CJK fonts"]
fn bandage_pixels() {
    let probe = pollster::block_on(crate::painter::Probe::isolated("aid")).unwrap();
    let mut d = Driver::new(true);
    d.recording = Some(Box::new(Recording {
        probe,
        frame: Default::default(),
        captures: 0,
    }));
    route(d);
}

#[cfg(feature = "gpu")]
impl Recording {
    fn verify(&mut self, ctx: &Context, size: [u32; 2], labels: [&str; 4], boxes: [Rect; 4]) {
        use wgpu::TextureFormat::Bgra8UnormSrgb;
        let name = [
            "bleeding",
            "cancelled",
            "interrupted",
            "dressing",
            "dressed",
            "rested",
            "reopened",
        ][self.captures];
        let frame = &mut self.frame;
        let scale = frame.pixels_per_point;
        assert_eq!(scale, 1.25);
        let screen = Rect::from_min_size(
            egui::Pos2::ZERO,
            egui::vec2(size[0] as f32, size[1] as f32) / scale,
        );
        for (i, rect) in boxes.iter().enumerate() {
            assert!(screen.contains_rect(*rect), "Offscreen care label {i}");
            assert!(
                boxes[..i].iter().all(|other| !other.intersects(*rect)),
                "Overlapping care label {i}"
            );
        }
        // Replay the exact same geometry without the four labels. Their pixel
        // contribution must survive clipping, later overlays and compositing.
        let mut control = egui::FullOutput {
            pixels_per_point: scale,
            shapes: frame.shapes.clone(),
            ..Default::default()
        };
        control.shapes.retain(|s| !matches!(&s.shape, egui::Shape::Text(t) if labels.iter().any(|prefix| t.galley.text().starts_with(prefix))));
        assert_eq!(frame.shapes.len() - control.shapes.len(), 4);
        let actual = self
            .probe
            .capture(ctx, frame, name, size, Bgra8UnormSrgb)
            .unwrap();
        let blank = self
            .probe
            .capture(
                ctx,
                &mut control,
                &format!("{name}-control"),
                size,
                Bgra8UnormSrgb,
            )
            .unwrap();
        let changed = boxes.map(|rect| {
            let mut count = 0;
            for y in (scale * rect.top()).ceil() as usize..(scale * rect.bottom()).floor() as usize
            {
                for x in
                    (scale * rect.left()).ceil() as usize..(scale * rect.right()).floor() as usize
                {
                    let i = 4 * (size[0] as usize * y + x);
                    if (0..3).any(|c| actual[i + c].abs_diff(blank[i + c]) > 32) {
                        count += 1;
                    }
                }
            }
            count
        });
        eprintln!("Care labels {name} changed pixels {changed:?}");
        assert!(changed.iter().all(|&n| n > 50));
        self.captures += 1;
    }
}
