//! Verify the three-port planning tower with a separately saved six-tray design.
use super::circuit::*;
use super::*;
use exa_protocol::ColumnDesign;

fn connections(d: &mut Driver, restart: bool) -> [u64; 2] {
    inspect(
        d,
        Kind::Column,
        [0, 81, 16],
        [0.5, 81., 13.5],
        [1., 82.4, 17.],
        |g| g.frame().world.terrain.equipment.len() == if restart { 12 } else { 11 },
    );
    let p = d.game.inspection().unwrap();
    assert_eq!(p.assembly, Assembly::Idle);
    assert_eq!(p.ports().count(), 3);
    assert_eq!(p.device.size(), [2, 6, 2]);
    let master = p.device.id;
    let revision = p.device.revision;
    visible(d, "规划塔　·　未运行　·　工艺未经验证，接塔管组暂停。");
    d.process("检查三罐外部接管");
    assert_eq!(d.game.inspection().unwrap().assembly, Assembly::Waiting);
    wait(&mut d.game, |g| {
        matches!(g.inspection().unwrap().assembly, Assembly::Report(_))
    });
    let Assembly::Report(r) = d.game.inspection().unwrap().assembly else {
        unreachable!()
    };
    assert!(r.valid() && r.master_id == master && r.master_kind == Kind::Column);
    assert_eq!(r.status, AssemblyStatus::Complete);
    assert_eq!(r.lines.len(), 3);
    let mut lines = vec![];
    for (i, origin) in [[-5, 84, 16], [4, 86, 16], [4, 81, 16]]
        .into_iter()
        .enumerate()
    {
        let l = &r.lines[i];
        let tank = find(&d.game, origin);
        assert!(l.valid && l.port == i as u8 && tank.kind == Kind::Vessel);
        assert_eq!(l.tank_id, Some(tank.id));
        assert_eq!(l.pump_id.is_some(), i == 0);
        assert!(l.valve_id.is_some());
        lines.push(format!(
            "通过　{}",
            crate::inspection::report::line(Kind::Column, l)
        ));
    }
    let feed = find(&d.game, [-5, 84, 16]);
    assert_eq!(feed.contents.len(), 2);
    assert!(feed.contents.iter().all(|m| m.moles == 20.));
    let feed_revision = feed.revision;
    let _ = d.key(Key::PageDown, false, egui::Key::PageDown);
    for _ in 0..48 {
        d.idle();
    }
    for l in lines {
        visible(d, &l);
    }
    visible(d, "关闭  Esc");
    close(d);
    eprintln!("Three complete lines and paused feed verified, restart={restart}");
    [revision, feed_revision]
}

fn kit(g: &mut Controller) {
    thread::sleep(Duration::from_millis(600));
    assert_eq!(
        g.dispatch(g.frame().scope, Command::Chat("/industry kit".into()))
            .dispatch,
        Some(Ok(()))
    );
    wait(g, |g| slot(g, Kind::Column).is_some());
    select(g, Kind::Column);
}

#[test]
#[ignore = "Requires a new EXA_COLUMN_RUN from industry column::prepare and exclusive loopback"]
fn three_vessels() {
    exercise(|_, _| {});
}

#[cfg(feature = "gpu")]
#[test]
#[ignore = "Requires fresh column::prepare, Vulkan, CJK fonts and exclusive loopback"]
fn column_target_pixels() {
    exercise(target::tower);
}

fn exercise(mut observe: impl FnMut(&mut Driver, bool)) {
    let mut first = None;
    run("EXA_COLUMN_RUN", "column", |d, restart, paths| {
        let [master, feed] = connections(d, restart);
        observe(d, restart);
        let expected = ColumnDesign {
            diameter: 3,
            ..Default::default()
        };
        assert!(d.game.industry().unwrap().column.is_none());
        teleport(&mut d.game, [12.5, 81., 13.5], |_| true);
        let origin = [12, 81, 16];
        if !restart {
            design::freeze(d, paths, &expected);
        }
        kit(&mut d.game);
        if restart {
            assert!(d.game.design().is_none() && d.game.industry().unwrap().column.is_none());
        }
        design::specs(d, paths, &expected, restart);
        if !restart {
            let g = &mut d.game;
            capture(g);
            aim(g, [12.5, 80.99, 16.5]);
            let build = g.industry().unwrap();
            assert_eq!(build.quantity, 1);
            let preview = build.preview.unwrap();
            assert_eq!(preview.blocked, None);
            assert_eq!(preview.device.origin, origin);
            assert_eq!(preview.device.size(), [3, 8, 3]);
            assert_eq!(preview.device.column_design.as_ref(), Some(&expected));
            assert_eq!(press(g, input::Button::Right).dispatch, Some(Ok(())));
            wait(g, |g| {
                slot(g, Kind::Column).is_none()
                    && g.frame()
                        .world
                        .terrain
                        .equipment
                        .values()
                        .any(|v| v.origin == origin)
            });
        }
        let mut current = find(&d.game, origin).clone();
        current.reading = None;
        assert_eq!(current.kind, Kind::Column);
        assert_eq!(current.column_design, Some(expected));
        assert_eq!(current.size(), [3, 8, 3]);
        let revision = current.revision;
        if let Some(saved) = &first {
            assert_eq!(saved, &current);
        } else {
            first = Some(current);
        }
        [master, feed, revision]
    });
}
