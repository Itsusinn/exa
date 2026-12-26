//! Inspect a complete nine-line loop and build a separate set of planning equipment.
use super::circuit::*;
use super::*;
use exa_client_runtime::settings::Paths;
use exa_protocol::{ColumnDesign, PipeAnchor};

fn report(d: &mut Driver, restart: bool) {
    inspect(
        d,
        Kind::RefluxColumn,
        [0, 81, 16],
        [1.5, 81., 13.5],
        [1., 82.4, 17.],
        |g| g.frame().world.terrain.equipment.contains_key(&1),
    );
    let p = d.game.inspection().unwrap();
    assert_eq!(p.device.id, 1);
    assert_eq!(p.assembly, Assembly::Idle);
    assert_eq!(p.ports().count(), 5);
    assert!(p.ports().any(|p| p.role == Some("再沸蒸气返回")));
    visible(d, "规划塔　·　未运行　·　工艺未经验证，接塔管组暂停。");
    assert!(d.complete.iter().any(|t| t.contains("再沸蒸气返回")));
    visible(d, "仅检查接管结构，不能证明工艺合格或已投运。");
    d.process("检查冷凝、回流与再沸工艺接管");
    assert_eq!(d.game.inspection().unwrap().assembly, Assembly::Waiting);
    wait(&mut d.game, |g| {
        matches!(g.inspection().unwrap().assembly, Assembly::Report(_))
    });
    let Assembly::Report(r) = d.game.inspection().unwrap().assembly else {
        unreachable!()
    };
    assert!(r.valid() && r.master_id == 1 && r.master_kind == Kind::RefluxColumn);
    assert_eq!(r.status, AssemblyStatus::Complete);
    assert_eq!(r.lines.len(), 9);
    let id = r.request_id;
    let labels = r
        .lines
        .iter()
        .enumerate()
        .map(|(index, l)| {
            assert!(l.valid && usize::from(l.port) == index);
            format!(
                "通过　{}",
                crate::inspection::report::line(Kind::RefluxColumn, l)
            )
        })
        .collect::<Vec<_>>();
    d.idle();
    visible(d, &format!("接管完整　主机 #1　请求 #{id}"));
    let mut shown = [false; 9];
    for page in 0..3 {
        for _ in 0..32 {
            d.idle();
        }
        for (i, line) in labels.iter().enumerate() {
            shown[i] |= d.complete.contains(line);
        }
        if shown.iter().all(|v| *v) {
            break;
        }
        if page != 2 {
            let _ = d.key(Key::PageDown, false, egui::Key::PageDown);
        }
    }
    assert_eq!(shown, [true; 9]);
    assert!(labels[4].contains("回流返回") && labels[8].contains("塔底产品"));
    eprintln!("Nine complete lines for request {id}, restart={restart}");
    close(d);
}

fn build(d: &mut Driver, kind: Kind, z: i32) -> Equipment {
    let g = &mut d.game;
    teleport(g, [40.5, 81., z as f32 - 2.5], |_| true);
    select(g, kind);
    capture(g);
    aim(g, [40.5, 80.99, z as f32 + 0.5]);
    let origin = [40, 81, z];
    let before = g.industry().unwrap().quantity;
    assert_eq!(before, if kind == Kind::Tee { 2 } else { 1 });
    let last = if kind == Kind::Tee { 11 } else { 0 };
    for axis in 0..=last {
        let preview = g.industry().unwrap().preview.unwrap();
        let v = &preview.device;
        assert_eq!(preview.blocked, None);
        assert_eq!((v.kind, v.origin, v.axis), (kind, origin, axis));
        assert_eq!(
            v.column_design,
            kind.is_column().then(ColumnDesign::default)
        );
        if kind == Kind::Tee {
            assert_eq!(
                exa_client_session::presentation::equipment_ports(v).len(),
                3
            );
        }
        if axis < last {
            assert_eq!(tap(g, Key::R, false).dispatch, Some(Ok(())));
        }
    }
    assert_eq!(press(g, input::Button::Right).dispatch, Some(Ok(())));
    wait(g, |g| {
        g.industry().is_some_and(|b| b.quantity + 1 == before)
            && g.frame()
                .world
                .terrain
                .equipment
                .values()
                .any(|v| v.origin == origin)
    });
    let new = find(g, origin).clone();
    assert_eq!((new.kind, new.axis), (kind, last));
    assert_eq!(
        new.column_design,
        kind.is_column().then(ColumnDesign::default)
    );
    assert!(!new.unit_enabled && new.contents.is_empty());
    eprintln!("Placed {:?} #{} at {origin:?} axis {last}", kind, new.id);
    after_edit(g);
    new
}

fn fifth_port(d: &mut Driver, boiler: &Equipment) {
    let g = &mut d.game;
    teleport(g, [44.5, 81., 46.5], |_| true);
    select(g, Kind::Pipe);
    capture(g);
    aim(g, [43., 81.5, 46.5]);
    assert_eq!(tap(g, Key::P, false).dispatch, Some(Ok(())));
    let key = PipeAnchor {
        id: boiler.id,
        revision: boiler.revision,
        port: 4,
    };
    let b = g.industry().unwrap();
    let stock = b.quantity;
    assert_eq!(b.route.target.unwrap().key, key);
    assert_eq!(press(g, input::Button::Right).dispatch, Some(Ok(())));
    wait(g, |g| g.industry().unwrap().route.pending.is_none());
    let route = g.industry().unwrap().route;
    assert_eq!(route.start.unwrap().key, key);
    assert_eq!(route.receipt.unwrap().retained, Some(key));
    assert!(tap(g, Key::Escape, false).cancel_route);
    wait(g, |g| g.industry().unwrap().route.pending.is_none());
    let b = g.industry().unwrap();
    assert!(!b.route.active && b.route.start.is_none() && b.quantity == stock);
    capture(g);
    enter(d, key.id, key.revision);
    let p = d.game.inspection().unwrap();
    assert_eq!(
        p.ports().find(|v| v.id == 4).unwrap().role,
        Some("热水出口")
    );
    assert!(d.complete.iter().any(|s| s.contains("热水出口")));
    visible(d, "启用单元");
    d.process("目标温度");
    d.idle();
    visible(d, "持液温度（250–600 K）");
    expand(d);
    visible(d, "独立单元试验需先启用。连接蒸馏塔时整组暂停。");
    close(d);
    eprintln!("Cancelled fifth-port pipe start with all {stock} pipes retained");
}

fn construct(d: &mut Driver, paths: &Paths) {
    thread::sleep(Duration::from_millis(600));
    assert_eq!(
        d.game
            .dispatch(d.game.frame().scope, Command::Chat("/industry kit".into()))
            .dispatch,
        Some(Ok(()))
    );
    wait(&mut d.game, |g| slot(g, Kind::Tee).is_some());
    design::save(d, paths);
    select(&mut d.game, Kind::RefluxColumn);
    design::specs(d, paths, &ColumnDesign::default(), true);
    build(d, Kind::RefluxColumn, 32);
    build(d, Kind::Condenser, 38);
    let boiler = build(d, Kind::Reboiler, 44);
    let tee = build(d, Kind::Tee, 50);
    aim(&mut d.game, [40.5, 81.5, 50.5]);
    enter(d, tee.id, tee.revision);
    visible(d, "一入两出液体分流　姿态 12 / 12");
    close(d);
    fifth_port(d, &boiler);
}

#[test]
#[ignore = "Requires a fresh EXA_REFLUX_RUN from industry reflux::prepare and exclusive loopback"]
fn planning_loop() {
    exercise(|_, _| {});
}

#[cfg(feature = "gpu")]
#[test]
#[ignore = "Requires fresh reflux::prepare, Vulkan, CJK fonts and exclusive loopback"]
fn reflux_target_pixels() {
    exercise(target::tower);
}

fn exercise(mut observe: impl FnMut(&mut Driver, bool)) {
    let mut saved = None;
    run("EXA_REFLUX_RUN", "reflux", |d, restart, paths| {
        report(d, restart);
        observe(d, restart);
        if !restart {
            construct(d, paths);
        }
        teleport(&mut d.game, [40.5, 81., 41.5], |g| {
            [32, 38, 44, 50].iter().all(|&z| {
                g.frame()
                    .world
                    .terrain
                    .equipment
                    .values()
                    .any(|e| e.origin == [40, 81, z])
            })
        });
        let devices = [32, 38, 44, 50].map(|z| {
            let mut e = find(&d.game, [40, 81, z]).clone();
            e.reading = None;
            e
        });
        let revisions = [0, 2, 3].map(|i| devices[i].revision);
        if let Some(first) = &saved {
            assert_eq!(first, &devices);
        } else {
            saved = Some(devices);
        }
        assert_eq!(
            exa_client_runtime::design::read(paths).unwrap(),
            ColumnDesign::default()
        );
        revisions
    });
}
