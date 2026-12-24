//! Keep an inspection open while a second operator changes an inlet pump.
use super::circuit::*;
use super::*;
use exa_native_client::{industry, settings::Paths};
use exa_protocol::TankSize;
use std::io::Write;

const SIZE: TankSize = TankSize {
    diameter: 4,
    height: 6,
};
const SITE: [i32; 3] = [8, 81, 27];
const PUMP: [i32; 3] = [-3, 81, 16];
const MASTER: [i32; 3] = [0, 81, 16];

fn build(d: &mut Driver, paths: &Paths) {
    let g = &mut d.game;
    teleport(g, [8.5, 81., 24.5], |g| {
        g.frame().world.terrain.equipment.len() == 14
    });
    assert_eq!(find(g, [8, 81, 16]).tank_size, Some(SIZE));
    thread::sleep(Duration::from_millis(600));
    assert_eq!(
        g.dispatch(g.frame().scope, Command::Chat("/industry kit".into()))
            .dispatch,
        Some(Ok(()))
    );
    wait(g, |g| slot(g, Kind::Tank).is_some());
    select(g, Kind::Tank);
    let point = [8.5, 80.99, 27.5];
    aim(g, point);
    super::design::tank(d, paths, SIZE);
    let g = &mut d.game;
    capture(g);
    aim(g, point);
    let spec = g.industry().unwrap();
    assert_eq!(spec.quantity, 2);
    let preview = spec.preview.unwrap();
    assert!(preview.blocked.is_none());
    assert_eq!(preview.device.origin, SITE);
    assert_eq!(preview.device.tank_size, Some(SIZE));
    assert_eq!(press(g, input::Button::Right).dispatch, Some(Ok(())));
    wait(g, |g| {
        g.industry().is_some_and(|b| b.quantity == 1)
            && g.frame().world.terrain.equipment.len() == 15
    });
    assert_eq!(find(g, SITE).tank_size, Some(SIZE));
    super::design::blur_tank(d, paths, SIZE);
}

fn check_report(d: &mut Driver, status: AssemblyStatus) -> u64 {
    let p = d.game.inspection().unwrap();
    let Assembly::Report(r) = p.assembly else {
        panic!("Expected a report")
    };
    assert!(r.valid() && r.master_id == p.device.id && r.master_kind == Kind::HeatExchanger);
    assert_eq!(r.status, status);
    let id = r.request_id;
    let summary = match status {
        AssemblyStatus::Complete => "接管完整",
        AssemblyStatus::Incomplete => "接管不完整",
        AssemblyStatus::Stale => "报告已失效，请重新检查。",
        AssemblyStatus::Rejected => panic!("Unexpected rejection"),
    };
    let header = format!("{summary}　主机 #{}　请求 #{id}", r.master_id);
    let mut lines = vec![];
    if status != AssemblyStatus::Stale {
        assert_eq!(r.lines.len(), 4);
        for (i, l) in r.lines.iter().enumerate() {
            let z = if i < 2 { 16 } else { 18 };
            let inlet = i % 2 == 0;
            let device = |x| find(&d.game, [x, 81, z]).id;
            assert_eq!(l.port, i as u8);
            assert_eq!(l.tank_id, Some(device(if inlet { -5 } else { 3 })));
            assert_eq!(l.pump_id, inlet.then(|| device(-3)));
            assert_eq!(l.valve_id, inlet.then(|| device(-2)));
            let broken = status == AssemblyStatus::Incomplete && i == 0;
            assert_eq!(l.valid, !broken);
            assert_eq!(l.message.contains("泵方向错误"), broken);
            let prefix = if broken { "待处理" } else { "通过" };
            lines.push(format!(
                "{prefix}　{}",
                crate::inspection::report::line(Kind::HeatExchanger, l)
            ));
        }
    }
    let _ = d.key(Key::PageDown, false, egui::Key::PageDown);
    for _ in 0..48 {
        d.idle();
    }
    visible(d, &header);
    for line in &lines {
        visible(d, line);
    }
    if status == AssemblyStatus::Stale {
        assert!(!d.labels.contains("通过　端口") && !d.labels.contains("待处理　端口"));
    }
    eprintln!(
        "Exchanger report {id}: {status:?}, {} lines displayed",
        lines.len()
    );
    id
}

fn request(d: &mut Driver, reversed: bool) -> u64 {
    let tick = |g: &Controller| g.frame().world.online().unwrap().tick().unwrap();
    let end = tick(&d.game) + 16;
    wait(&mut d.game, |g| tick(g) >= end);
    d.process("检查换热单元结构");
    assert_eq!(d.game.inspection().unwrap().assembly, Assembly::Waiting);
    wait(&mut d.game, |g| {
        matches!(g.inspection().unwrap().assembly, Assembly::Report(_))
    });
    check_report(
        d,
        if reversed {
            AssemblyStatus::Incomplete
        } else {
            AssemblyStatus::Complete
        },
    )
}

// Derived readings arrive independently of the revisioned device state.
fn facts(g: &Controller, origin: [i32; 3]) -> Equipment {
    let mut value = find(g, origin).clone();
    value.reading = None;
    value
}

fn inspect_pair([a, b]: &mut [Driver; 2], restart: bool) -> [(u64, u64); 3] {
    inspect(
        a,
        Kind::HeatExchanger,
        MASTER,
        [0.5, 81., 13.5],
        [1., 81.5, 17.5],
        |g| g.frame().world.terrain.equipment.len() == 15,
    );
    assert_eq!(a.game.inspection().unwrap().assembly, Assembly::Idle);
    inspect(
        b,
        Kind::Pump,
        PUMP,
        [-2.5, 81., 13.5],
        [-2.5, 81.5, 16.5],
        |g| g.frame().world.terrain.equipment.len() == 15,
    );
    assert!(!find(&b.game, PUMP).pump_reversed);
    let mut id = request(a, false);
    if !restart {
        for reversed in [true, false] {
            submit(b, "反转泵向", model::Change::Reverse(reversed));
            let pump = facts(&b.game, PUMP);
            assert_eq!(pump.pump_reversed, reversed);
            wait(&mut a.game, |g| {
                facts(g, PUMP) == pump
                    && matches!(g.inspection().unwrap().assembly, Assembly::Report(r) if r.status==AssemblyStatus::Stale)
            });
            assert_eq!(check_report(a, AssemblyStatus::Stale), id);
            let next = request(a, reversed);
            assert_ne!(next, id);
            id = next;
        }
    }
    close(a);
    close(b);
    let tank = find(&a.game, SITE);
    assert_eq!(tank.kind, Kind::Tank);
    assert_eq!(tank.tank_size, Some(SIZE));
    assert_eq!(
        industry::process_capacity_m3(tank),
        industry::capacity_m3(SIZE).unwrap()
    );
    assert_ne!(tank.id, find(&a.game, [8, 81, 16]).id);
    [MASTER, PUMP, SITE].map(|origin| {
        let device = facts(&a.game, origin);
        assert_eq!(device, facts(&b.game, origin));
        (device.id, device.revision)
    })
}

#[test]
#[ignore = "Requires a new EXA_ASSEMBLY_RUN from assembly::prepare and exclusive loopback"]
fn pump_and_report() {
    let root = super::paired::directory("EXA_ASSEMBLY_RUN", "assembly");
    assert!(root.join("ready").symlink_metadata().unwrap().is_file());
    fs::File::create_new(root.join("started")).unwrap();
    let mut first = None;
    super::paired::paired(
        &root.join("live"),
        ["inspector", "mechanic"],
        |clients, starts, restart| {
            if !restart {
                build(&mut clients[0], &starts[0].paths);
            }
            let current = inspect_pair(clients, restart);
            if restart {
                assert_eq!(first, Some(current));
            } else {
                first = Some(current);
            }
        },
    );
    let [master, pump, tank] = first.unwrap().map(|v| v.1);
    writeln!(
        fs::File::create_new(root.join("reopened")).unwrap(),
        "{master} {pump} {tank}"
    )
    .unwrap();
}
