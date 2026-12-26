//! Drive the pump and valve from separate peers and compare their authoritative meters.
use super::circuit::*;
use super::*;

const PUMP: [i32; 3] = [-1, 81, 16];
const VALVE: [i32; 3] = [0, 81, 16];
const TANKS: [[i32; 3]; 2] = [[-4, 81, 16], [2, 81, 16]];

fn sample(g: &Controller, enabled: bool, opening: f64, reversed: bool) -> Option<([f64; 2], f64)> {
    let pump = find(g, PUMP);
    let valve = find(g, VALVE);
    if (pump.enabled, pump.pump_reversed, valve.opening) != (enabled, reversed, opening) {
        return None;
    }
    let [left, right] = TANKS.map(|origin| find(g, origin));
    let liters = [left, right].map(|tank| {
        assert_eq!(tank.contents.len(), 1);
        assert_eq!(tank.contents[0].material, "icheme:water");
        tank.contents[0].moles * 0.01801528
    });
    assert!((liters[0] + liters[1] - 7000.).abs() < 1e-6);
    for (tank, volume) in [left, right].into_iter().zip(liters) {
        let r = tank.reading.as_ref()?;
        if (r.volume_m3 * 1000. - volume).abs() > 1e-6 {
            return None;
        }
        assert!(r.pressure_pa?.is_finite() && r.temperature_k?.is_finite());
    }
    let q = pump.reading.as_ref()?.flow_m3_s;
    let rates = [
        -left.reading.as_ref()?.flow_m3_s,
        valve.reading.as_ref()?.flow_m3_s,
        right.reading.as_ref()?.flow_m3_s,
    ];
    if enabled && opening > 0. {
        if q <= 1e-6 || !rates.iter().all(|v| (v - q).abs() < 1e-9) {
            return None;
        }
    } else if q != 0. || rates != [0.; 3] {
        return None;
    }
    Some((liters, q))
}

fn observe(
    d: &mut Driver,
    enabled: bool,
    opening: f64,
    reversed: bool,
    before: Option<[f64; 2]>,
) -> [f64; 2] {
    let read = |g: &Controller| sample(g, enabled, opening, reversed);
    wait(&mut d.game, |g| {
        read(g).is_some_and(|(now, _)| {
            before.is_none_or(|old| old[0] - now[0] > 1. && now[1] - old[1] > 1.)
        })
    });
    let (liters, q) = read(&d.game).unwrap();
    d.idle();
    let rate = if q == 0. {
        "0.000".to_owned()
    } else {
        format!("+{:.3}", q * 1000.)
    };
    visible(d, &format!("实测流量　{rate} L/s"));
    let p = d.game.inspection().unwrap();
    assert!(!p.busy() && p.error.is_empty());
    match p.device.kind {
        Kind::Pump => {
            let state = if enabled { "开启" } else { "关闭" };
            let face = if reversed { "−X" } else { "+X" };
            visible(d, &format!("设定{state}　泵向 {face}"));
            visible(d, if enabled { "停止泵" } else { "启动泵" });
        }
        Kind::Valve => {
            visible(d, &format!("设定开度 {}%", opening * 100.));
            visible(
                d,
                match opening {
                    0. => "当前 全关",
                    0.25 => "当前 25%",
                    0.5 => "当前 50%",
                    _ => unreachable!(),
                },
            );
        }
        _ => unreachable!(),
    }
    eprintln!("Device {}: {rate} L/s, pump enabled={enabled}, reversed={reversed}, valve={opening}, tanks {liters:?} L",p.device.id);
    liters
}

fn stationary(clients: &mut [Driver; 2], enabled: bool, opening: f64, reversed: bool) -> [f64; 2] {
    let [a, b] = clients;
    let expected = observe(a, enabled, opening, reversed, None);
    assert_eq!(observe(b, enabled, opening, reversed, None), expected);
    for d in clients {
        let tick = |g: &Controller| g.frame().world.online().unwrap().tick().unwrap();
        let end = tick(&d.game) + 31;
        wait(&mut d.game, |g| {
            let (liters, rate) = sample(g, enabled, opening, reversed).unwrap();
            assert_eq!((liters, rate), (expected, 0.));
            tick(g) >= end
        });
    }
    expected
}

fn open([a, b]: &mut [Driver; 2]) {
    for (d, kind, origin, z) in [(a, Kind::Pump, PUMP, 19.5), (b, Kind::Valve, VALVE, 13.5)] {
        let x = origin[0] as f32 + 0.5;
        inspect(d, kind, origin, [x, 81., z], [x, 81.5, 16.5], |g| {
            g.frame().world.terrain.equipment.len() == 6
        });
        assert_eq!(d.game.capture(), Capture::Free);
        let _ = d.key(Key::Tab, false, egui::Key::Tab);
        assert!(d.game.inspection().is_some() && d.page.controls.focus.is_some());
    }
}

fn operate(clients: &mut [Driver; 2]) {
    let initial = stationary(clients, false, 0.5, false);
    assert!(initial[0] < initial[1]);
    submit(&mut clients[0], "启动泵", model::Change::Pump(true));
    for d in &mut *clients {
        observe(d, true, 0.5, false, Some(initial));
    }
    let a = &mut clients[0];
    // A completed frame invalidates an undispatched pump button.
    let old = a.game.inspection().unwrap().toggle_pump().unwrap();
    let stale = a.click(&Button::Process("停止泵", old)).request.unwrap();
    a.idle();
    assert_eq!(
        stale.dispatch(&mut a.page, &mut a.game),
        Err(CommandError::Stale)
    );
    assert!(a.game.inspection().unwrap().device.enabled);
    expand(a);
    visible(a, "生存需供电，沙盒使用测试动力。关闭时隔离流路。");
    let _ = a.key(Key::PageUp, false, egui::Key::PageUp);
    for _ in 0..48 {
        a.idle();
    }
    submit(&mut clients[1], "全关", model::Change::Valve(0.));
    let closed = stationary(clients, true, 0., false);
    submit(&mut clients[1], "25%", model::Change::Valve(0.25));
    for d in &mut *clients {
        observe(d, true, 0.25, false, Some(closed));
    }
    submit(&mut clients[0], "停止泵", model::Change::Pump(false));
    let stopped = stationary(clients, false, 0.25, false);
    submit(&mut clients[0], "反转泵向", model::Change::Reverse(true));
    assert_eq!(stationary(clients, false, 0.25, true), stopped);
}

#[test]
#[ignore = "Requires a new EXA_VALVE_RUN from valve::prepare and exclusive loopback"]
fn shared_circuit() {
    let mut saved = None;
    super::paired::operators("EXA_VALVE_RUN", "valve", |clients, _, restart| {
        open(clients);
        if !restart {
            operate(clients);
        }
        let liters = stationary(clients, false, 0.25, true);
        if restart {
            assert_eq!(saved, Some(liters));
        } else {
            saved = Some(liters);
        }
        for d in &mut *clients {
            close(d);
        }
        [PUMP, VALVE, TANKS[1]].map(|origin| {
            let [a, b] = clients.each_ref().map(|d| find(&d.game, origin));
            assert_eq!((a.id, a.revision), (b.id, b.revision));
            (a.id, a.revision)
        })
    });
}
