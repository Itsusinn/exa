//! Isolated local server with real QUIC, Session and near and distant scheduling. Accept CPU resources only.
use super::*;
use crate::{Command, Flow};
use exa_protocol::GameMode;

fn wait_world(host: &mut Host, destination: Option<[i32; 2]>, columns: usize) -> BTreeSet<Ticket> {
    let deadline = Instant::now() + Duration::from_secs(60);
    loop {
        host.tick(0., None);
        let f = host.frame();
        assert!(
            Instant::now() < deadline && matches!(f.flow, Flow::Entering | Flow::World),
            "Session wait failed: {f:?}"
        );
        let center = f.world.distant.center;
        let generation = f.generation;
        let frame = host.update_terrain(|_, _| true).unwrap();
        assert_eq!((frame.near_error, frame.far_error), (None, None));
        assert!(frame.attempts <= 2);
        if frame.near_columns() == columns
            && frame.work.near_pending == 0
            && frame.destination_ready()
            && destination.is_none_or(|expected| center == expected)
        {
            let r = frame.coverage().unwrap();
            assert_eq!(r.near_current, columns * 8);
            assert_eq!(r.near_total, r.near_current);
            assert_eq!(frame.network.unwrap().session, generation);
            if r.uploaded != 0 {
                assert!(frame.visible().any(|r| r.vertices != 0));
                eprintln!("generation={generation} center={center:?} {r:?}");
                return frame.visible().map(|r| r.ticket).collect();
            }
        }
        thread::sleep(Duration::from_millis(2));
    }
}

#[test]
fn isolated_login_teleport_disconnect_and_reconnect() {
    let dir = crate::host_dir::create("terrain", false);
    let mut host = Host::with_launcher(exa_local_server::start);
    assert!(host.set_identity_path(dir.join("client.uuid")));
    let enter = || Destination::Singleplayer {
        save: dir.join("world.bin"),
        name: "Terrain".into(),
        mode: GameMode::Sandbox,
    };
    host.enter(enter());
    let _ = wait_world(&mut host, None, 49);
    host.dispatch(
        host.frame().scope,
        Command::Chat("/tp -200.5 110 300.5".into()),
    )
    .unwrap();
    let before = wait_world(&mut host, Some([-13, 18]), 49);
    host.disconnect();
    let frame = host.update_terrain(|_, _| unreachable!()).unwrap();
    assert!(before.is_subset(&frame.changes.released));
    assert_eq!(frame.visible().count(), 0);
    let end = Instant::now() + Duration::from_secs(30);
    while host.frame().flow != Flow::Home {
        host.tick(0., None);
        assert!(Instant::now() < end);
        thread::sleep(Duration::from_millis(5));
    }
    assert!(!host.frame().local_error);
    host.enter(enter());
    let after = wait_world(&mut host, None, 49);
    assert!(before.is_disjoint(&after));
    // At the world corner the authority can send only four columns per
    // axis. The renderer must accept that exact cut after a full-size one.
    host.dispatch(
        host.frame().scope,
        Command::Chat("/tp -32760 110 32760".into()),
    )
    .unwrap();
    let _ = wait_world(&mut host, Some([-2048, 2047]), 16);
    host.request_exit();
    let end = Instant::now() + Duration::from_secs(30);
    while host.frame().flow != Flow::Exited {
        host.tick(0., None);
        assert!(Instant::now() < end && !host.frame().local_error);
        thread::sleep(Duration::from_millis(5));
    }
    assert!(dir.join("world.bin").is_file());
}
