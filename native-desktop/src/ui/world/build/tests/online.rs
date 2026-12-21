//! 独占本机沙盒。只有经确认的布局才执行请求，不直接构造聊天、规格或建造命令。
use super::*;
use exa_native_client::Flow;
use std::{
    fs,
    path::{Path, PathBuf},
    thread,
    time::Instant,
};
use winit::{
    dpi::PhysicalPosition,
    event::{DeviceId, ElementState, Ime, MouseButton, WindowEvent},
};

fn wait(d: &mut Driver, ready: impl Fn(&Controller) -> bool) {
    let deadline = Instant::now() + Duration::from_secs(45);
    loop {
        let c = &mut d.controls;
        c.tick_world(0., &Forbidden);
        let f = c.game.frame();
        assert!(!f.local_error, "{}", f.status);
        if ready(&c.game) {
            return;
        }
        assert!(
            Instant::now() < deadline && !matches!(f.flow, Flow::Home | Flow::Exited),
            "{:?} {} {} {:?}",
            f.flow,
            f.status,
            f.world.container_error,
            c.game.industry()
        );
        thread::sleep(Duration::from_millis(10));
    }
}

fn capture(d: &mut Driver) {
    d.idle();
    d.window(WindowEvent::CursorMoved {
        device_id: DeviceId::dummy(),
        position: PhysicalPosition::new(510., 320.),
    });
    d.click();
    assert_eq!(d.controls.game.capture(), Capture::Captured);
}

fn select(d: &mut Driver, item: &str) {
    let slot = d
        .controls
        .game
        .frame()
        .world
        .inventory
        .slots
        .iter()
        .position(|v| v.as_ref().is_some_and(|i| i.item_id == item))
        .unwrap();
    assert!(slot < 9);
    d.tap(Key::Digit(slot as u8 + 1));
    wait(d, |g| {
        g.industry().is_some_and(|b| b.slot() as usize == slot)
    });
}

fn expect(d: &mut Driver, text: &str) {
    let out = d.layout();
    assert!(label(&out, text).is_some(), "未显示 {text}");
    assert_eq!(out.full.platform_output.num_completed_passes, 2);
    d.finish(out);
}

fn edit(d: &mut Driver, value: &str) {
    d.idle();
    assert!(d.controls.ui.editing());
    d.stroke(
        Logical::Character("a".into()),
        Some("a"),
        ModifiersState::CONTROL,
    );
    d.stroke(
        Logical::Character(value.into()),
        Some(value),
        ModifiersState::empty(),
    );
    d.idle();
}

fn aim(d: &mut Driver, at: [f32; 3]) {
    let c = &mut d.controls;
    let cam = c.game.camera().unwrap();
    let [x, y, z]: [f32; 3] = std::array::from_fn(|i| at[i] - cam.eye[i]);
    let motion = Event::Motion {
        dx: f64::from(x.atan2(-z) - cam.view.yaw) / 0.0025,
        dy: f64::from(cam.view.pitch - y.atan2(x.hypot(z))) / 0.0025,
    };
    c.translated(motion, c.ui.consumes(), false, &Forbidden);
}

fn container_hint(d: &mut Driver) {
    let m = d.controls.game.frame().world;
    let [x, y, z] = m.body.position.map(|v| v.floor() as i32);
    let registry = m.item_registry.as_ref().unwrap();
    let chest = (x - 3..=x + 3)
        .flat_map(|i| (z - 3..=z + 3).flat_map(move |j| (y - 1..=y + 1).map(move |k| [i, k, j])))
        .find(|&p| registry.block_item_id(m.terrain.get(p)) == Some("exa:chest"))
        .expect("出生点旁箱子");
    aim(d, chest.map(|v| v as f32 + 0.5));
    expect(d, "E 打开容器");
    expect(d, "B 规格");
}

fn point_at_button(d: &mut Driver, name: &str) {
    let out = d.layout();
    let center = label(&out, name).unwrap().to_vec2() * out.full.pixels_per_point;
    assert!(!d.finish(out));
    d.window(WindowEvent::CursorMoved {
        device_id: DeviceId::dummy(),
        position: PhysicalPosition::new(f64::from(center.x), f64::from(center.y)),
    });
    d.idle();
}

fn left(d: &mut Driver, state: ElementState) {
    d.window(WindowEvent::MouseInput {
        device_id: DeviceId::dummy(),
        button: MouseButton::Left,
        state,
    });
}

// 这次布局给出了离页请求，但没有呈现。下一次正常布局后再迟交原请求。
fn discard_leave(d: &mut Driver, destination: Panel, retained: &str) {
    let c = &mut d.controls;
    let scope = c.game.frame().scope;
    let (out, request) = c.ui.layout(&mut c.game, [1280, 800], 1.);
    let old = request.expect("没有收到离页请求");
    assert!(matches!(&old, Request::Build(s, _, action)
        if *s == scope && matches!(action.as_ref(), Action::Leave(ui) if ui.panel == destination)));
    drop(out);
    // Driver::layout 同时断言没有补发上帧的激活或离页。
    expect(d, retained);
    d.controls.dispatch_world(old, &Forbidden);
    assert_eq!(d.controls.ui.world.ui.panel, Panel::Build);
    assert_eq!(d.controls.game.frame().scope, scope);
    assert_eq!(d.controls.game.capture(), Capture::Free);
}

fn discarded_press(d: &mut Driver) {
    point_at_button(d, "应用并预览");
    left(d, ElementState::Pressed);
    drop(d.layout());
    left(d, ElementState::Released);
    let c = &mut d.controls;
    let (out, request) = c.ui.layout(&mut c.game, [1280, 800], 1.);
    assert!(request.is_none(), "未呈现的按下与下一帧释放配对");
    assert!(!d.finish(out));
}

fn discarded_tank_inputs(d: &mut Driver) {
    // 此前 F6 已将焦点移到应用。丢掉移到取消的那一帧，新 Enter 应命中原来的应用。
    let out = d.layout();
    let capacity = out
        .full
        .shapes
        .iter()
        .find_map(|s| match &s.shape {
            egui::Shape::Text(t) if t.galley.text().starts_with("有效容量") => {
                Some(t.galley.text().to_owned())
            }
            _ => None,
        })
        .unwrap();
    assert!(!d.finish(out));
    press(d, Key::F6, false, false);
    drop(d.layout());
    press(d, Key::Enter, false, false);
    let c = &mut d.controls;
    let (out, request) = c.ui.layout(&mut c.game, [1280, 800], 1.);
    assert!(matches!(request, Some(Request::Build(_, _, a)) if matches!(*a, Action::Apply(_))));
    drop(out);
    // 这次 Enter 和 Esc 同批到达，必须仅产生离页，不得延迟应用。
    press(d, Key::Enter, false, false);
    press(d, Key::Escape, false, false);
    discard_leave(d, Panel::None, &capacity);
    for (key, destination) in [(Key::Escape, Panel::None), (Key::Tab, Panel::Inventory)] {
        press(d, key, false, false);
        discard_leave(d, destination, &capacity);
    }

    point_at_button(d, "取消");
    left(d, ElementState::Pressed);
    d.idle();
    left(d, ElementState::Released);
    discard_leave(d, Panel::None, &capacity);

    eprintln!("丢弃键盘和鼠标离页后仍保留 {capacity}，未呈现的按下没有提交");
}

fn tank(d: &mut Driver) {
    capture(d);
    select(d, "exa:tank");
    container_hint(d);
    let original = d.controls.game.industry().unwrap().tank.unwrap();
    for (key, panel) in [(Key::Tab, Panel::Inventory), (Key::Escape, Panel::None)] {
        press(d, Key::B, false, false);
        assert!(d.controls.ui.modal());
        assert_eq!(d.controls.game.capture(), Capture::Free);
        d.tap(key);
        assert_eq!(d.controls.ui.world.ui.panel, panel);
        if panel == Panel::Inventory {
            d.tap(Key::Escape);
        }
        capture(d);
    }
    d.tap(Key::B);
    expect(d, "建造规格");
    discarded_press(d);
    let scope = d.controls.game.frame().scope;
    d.tap(Key::F6);
    edit(d, "7");
    expect(d, "范围内的整数");
    edit(d, "3");
    d.window(WindowEvent::Ime(Ime::Preedit("4".into(), None)));
    press(d, Key::Escape, false, false);
    d.window(WindowEvent::Ime(Ime::Disabled));
    d.idle();
    assert_eq!(d.controls.ui.world.ui.panel, Panel::Build);
    d.tap(Key::F6);
    press(d, Key::F6, true, false);
    d.idle();
    edit(d, "3");
    d.tap(Key::F6);
    edit(d, "13");
    expect(d, "范围内的整数");
    edit(d, "4");
    expect(d, "有效容量");
    assert_eq!(d.controls.game.frame().scope, scope);
    // 只布局不呈现，保留原请求至下一帧，验证过期确认不关页、不应用。
    let (out, old) = next_button(d);
    assert!(matches!(&old, Request::Build(_, _, a) if matches!(a.as_ref(), Action::Apply(_))));
    drop(out);
    d.idle();
    d.controls.dispatch_world(old, &Forbidden);
    assert_eq!(d.controls.ui.world.ui.panel, Panel::Build);
    assert_eq!(d.controls.game.industry().unwrap().tank, Some(original));
    discarded_tank_inputs(d);
    assert_eq!(d.controls.game.industry().unwrap().tank, Some(original));
    d.choose("应用并预览");
    assert_eq!(d.controls.ui.world.ui.panel, Panel::None);
    let size = d.controls.game.industry().unwrap().tank.unwrap();
    assert_eq!((size.diameter, size.height), (3, 4));
    let before = d.controls.game.industry().unwrap().quantity;
    assert_eq!(before, 2);
    capture(d);
    let g = &d.controls.game;
    assert_eq!(g.industry().unwrap().quantity, before);
    assert_eq!(g.frame().world.terrain.equipment.values().count(), 0);
    let origin = find_site(d);
    let b = d.controls.game.industry().unwrap();
    let device = b.preview.unwrap().device;
    assert_eq!(device.tank_size, Some(size));
    eprintln!("本地预览 {origin:?} 规格 {size:?} 数量 {before}");
    for state in [ElementState::Pressed, ElementState::Released] {
        d.window(WindowEvent::MouseInput {
            device_id: DeviceId::dummy(),
            button: MouseButton::Right,
            state,
        });
    }
    wait(d, |g| {
        g.industry().is_some_and(|b| b.quantity + 1 == before)
            && g.frame()
                .world
                .terrain
                .equipment
                .values()
                .any(|e| e.origin == origin && e.kind == device.kind && e.tank_size == Some(size))
    });
    let f = d.controls.game.frame();
    assert_eq!(f.world.terrain.equipment.values().count(), 1);
    eprintln!("权威回读 {origin:?} 规格 {size:?}，余量 {}", before - 1);
    let [x, y, z] = origin.map(|v| v as f32);
    aim(d, [x + 1.5, y + 1.5, z + 1.5]);
    let game = &d.controls.game;
    let mut view = View::new(game, Panel::None, &d.controls.ui.file.values);
    assert!(matches!(view.target, Some(Target::Equipment { .. })));
    let blocked = game.industry().unwrap().preview.unwrap().blocked;
    assert!(blocked.is_some());
    let mut prompts = Prompts::default();
    hint(&mut prompts, game, &mut view, Duration::ZERO);
    let combined = view.hint.unwrap();
    assert_eq!(combined.invalid, blocked.is_some());
    assert!(combined.text.contains(blocked.unwrap_or("右键建造")));
    eprintln!("准星 {}，阻挡 {}", combined.text, combined.invalid);
    // 沙盒没有居民，额外验证同一真实设备目标遇到上层 V 提示时的优先级。
    let mut priority = View::new(game, Panel::None, &d.controls.ui.file.values);
    priority.hint = Some(Hint {
        text: "V 与居民交谈",
        invalid: false,
    });
    hint(&mut prompts, game, &mut priority, Duration::ZERO);
    assert_eq!(priority.hint.unwrap().text, "V 与居民交谈");
    expect(d, "E 查看");
    expect(d, "B 规格");
}

fn find_site(d: &mut Driver) -> [i32; 3] {
    let [x, y, z] = d.controls.game.frame().world.body.position.map(f32::floor);
    for dx in -4..=4 {
        for dz in -4..=4 {
            aim(d, [x + dx as f32 + 0.5, y, z + dz as f32 + 0.5]);
            if let Some(p) = d
                .controls
                .game
                .industry()
                .unwrap()
                .preview
                .filter(|p| p.blocked.is_none())
            {
                return p.device.origin;
            }
        }
    }
    panic!("出生点附近未找到允许放置的罐位");
}

fn pipes(d: &mut Driver) {
    select(d, "exa:pipe");
    let axis = d.controls.game.industry().unwrap().axis;
    d.tap(Key::R);
    assert_ne!(axis, d.controls.game.industry().unwrap().axis);
    d.tap(Key::P);
    assert!(d.controls.game.industry().unwrap().route.active);
    expect(d, "铺管");
    d.tap(Key::Escape);
    let route = d.controls.game.industry().unwrap().route;
    assert!(!route.active && route.start.is_none());
    let pending = route.pending.unwrap();
    let held = route.held;
    assert!(!d.controls.ui.menu.visible());
    expect(d, "等待服务端确认取消草稿");
    wait(d, |g| g.industry().unwrap().route.pending.is_none());
    let route = d.controls.game.industry().unwrap().route;
    assert_eq!(route.receipt.unwrap().request, pending);
    assert_eq!(route.held, held);
    eprintln!(
        "R 旋转、P 开启、Esc 退出本地铺管，持有 {held}，反馈 {:?}",
        route.receipt
    );
    expect(d, "P 两点铺管");
}

fn next_button(d: &mut Driver) -> (Output, Request) {
    d.tap(Key::F6);
    press(d, Key::Enter, false, false);
    let c = &mut d.controls;
    let (out, request) = c.ui.layout(&mut c.game, [1280, 800], 1.);
    let request = request.expect("未生成建造规格请求");
    assert!(matches!(request, Request::Build(..)));
    (out, request)
}

fn wait_label(d: &mut Driver, text: &str) {
    let deadline = Instant::now() + Duration::from_secs(5);
    loop {
        let out = d.layout();
        let shown = label(&out, text).is_some();
        d.finish(out);
        if shown {
            return;
        }
        assert!(Instant::now() < deadline, "等待导入反馈超时 {text}");
        thread::sleep(Duration::from_millis(5));
    }
}

fn pending_import(d: &mut Driver) {
    // 真正派发后只暂存接收端。无论文件何时读完，原页在下一批离页之前都收不到结果。
    let deadline = Instant::now() + Duration::from_secs(5);
    loop {
        point_at_button(d, "导入塔体设计");
        left(d, ElementState::Pressed);
        d.idle();
        left(d, ElementState::Released);
        let c = &mut d.controls;
        let (out, request) = c.ui.layout(&mut c.game, [1280, 800], 1.);
        let request = request.expect("鼠标释放未生成导入请求");
        assert!(
            matches!(&request, Request::Build(_, _, a) if matches!(a.as_ref(), Action::Import(_)))
        );
        d.controls.dispatch_world(request, &Forbidden);
        let reader = std::mem::take(&mut d.controls.ui.world.build.reader);
        assert!(!d.finish(out));
        let pending = d.layout();
        let busy = label(&pending, "上一次读取尚未结束").is_some();
        if !busy {
            assert!(label(&pending, "正在读取设计").is_some());
        }
        assert!(!d.finish(pending));
        d.controls.ui.world.build.reader = reader;
        if !busy {
            return;
        }
        // 前次读取在失焦或离页时失效，但仍可能占用唯一名额。只在明确提示后重试。
        assert!(Instant::now() < deadline, "旧导入未释放读盘名额");
        d.idle();
    }
}

fn import_across_leave(d: &mut Driver) {
    pending_import(d);
    d.tap(Key::Escape);
    assert_eq!(d.controls.ui.world.ui.panel, Panel::None);
    capture(d);
    d.tap(Key::B);
    expect(d, "尚无建造设计");
    pending_import(d);
    assert!(d.controls.game.industry().unwrap().column.is_none());
    press(d, Key::Escape, false, false);
    discard_leave(d, Panel::None, "正在读取设计");
    wait_label(d, "塔高 8");
    eprintln!("已呈现离页使原导入失效，丢弃离页后同一路径的原导入正常回交");
}

fn tower(d: &mut Driver) {
    select(d, "exa:column");
    d.tap(Key::B);
    expect(d, "导入塔体设计");
    let (out, old) = next_button(d);
    drop(out);
    // 丢帧不启动工作，晚交旧请求也不能影响新布局。
    expect(d, "导入塔体设计");
    d.controls.dispatch_world(old, &Forbidden);
    expect(d, "导入塔体设计");
    d.choose("导入塔体设计");
    wait_label(d, "导入失败");

    let path = &d.controls.ui.paths.column_design;
    fs::create_dir_all(path.parent().unwrap()).unwrap();
    let file = r#"{"design":{"diameter":3,"spec":{"butane_fraction":0.5,"distillate_fraction":0.5,"feed_mol_s":1.0,"feed_temperature_k":330.0,"feed_tray":3,"pressure_pa":400000.0,"reflux_ratio":2.0,"trays":6},"thermo_revision":"butane-pentane-pr78-cp298-r1"},"schema":1}"#;
    fs::write(path, file).unwrap();
    d.tap(Key::Escape);
    capture(d);
    d.tap(Key::B);
    let (out, request) = next_button(d);
    d.controls.dispatch_world(request, &Forbidden);
    // 工作已派发，但在收结果前失焦，再用相同路径打开一次。
    d.controls.focus(false, &Forbidden);
    assert!(!d.finish(out));
    d.controls.focus(true, &Forbidden);
    capture(d);
    d.tap(Key::B);
    expect(d, "尚无建造设计");
    assert!(d.controls.game.industry().unwrap().column.is_none());
    import_across_leave(d);
    assert_eq!(
        d.controls.game.industry().unwrap().column.unwrap().diameter,
        3
    );
    d.choose("应用并预览");
    assert!(!d.controls.ui.modal());
    eprintln!("塔体导入丢帧、文件错误、失焦后重开与重试通过");
}

#[test]
#[ignore = "单独授权的 IPv4 TLS QUIC 沙盒及全新 EXA_HOST_TEST_DIR"]
fn sandbox_specs() {
    let root = PathBuf::from(std::env::var_os("EXA_HOST_TEST_DIR").unwrap());
    let target = Path::new(env!("CARGO_MANIFEST_DIR")).join("../target");
    assert!(root.is_absolute());
    assert!(root
        .parent()
        .unwrap()
        .canonicalize()
        .unwrap()
        .starts_with(target.canonicalize().unwrap()));
    fs::create_dir(&root).unwrap();
    eprintln!("独立单人沙盒 {root:?}");
    let mut d = Driver::at(&["--singleplayer"], root);
    for _ in 0..2 {
        let out = d.layout();
        assert!(!d.controls.finish_ui(out, true, None, &Forbidden));
    }
    wait(&mut d, |g| {
        let f = g.frame();
        f.flow == Flow::World && f.connected && f.local_running && f.world.body.grounded
    });
    d.controls.ui.context.on_end_pass(
        "B 页重排",
        std::sync::Arc::new(|ui| {
            if ui.ctx().current_pass_index() == 0 {
                ui.ctx().request_discard("检查确认只处理一次");
            }
        }),
    );
    capture(&mut d);
    d.tap(Key::Slash);
    assert!(d.controls.ui.editing());
    d.stroke(
        Logical::Character("industry kit".into()),
        Some("industry kit"),
        ModifiersState::empty(),
    );
    expect(&mut d, "/industry kit");
    d.tap(Key::Enter);
    wait(&mut d, |g| g.industry().is_some_and(|b| b.route.held == 16));
    d.tap(Key::Escape);
    tank(&mut d);
    pipes(&mut d);
    tower(&mut d);
    let effects = d.controls.game.request_exit();
    d.controls.apply(effects, &Forbidden);
    wait(&mut d, |g| {
        let f = g.frame();
        f.flow == Flow::Exited && !f.local_running && !f.shutdown_pending
    });
    eprintln!("本地服已保存并停止");
}
