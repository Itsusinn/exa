//! Isolated local server with real QUIC, Session and near and distant scheduling. Accept CPU resources only.
use super::*;
use crate::{Command, Flow};
use exa_protocol::GameMode;
use std::{
    fs,
    path::{Path, PathBuf},
    time::{SystemTime, UNIX_EPOCH},
};

fn wait_world(host: &mut Host, destination: Option<[i32; 2]>) -> BTreeSet<Ticket> {
    let deadline = Instant::now() + Duration::from_secs(60);
    loop {
        host.tick(0., None);
        let f = host.frame();
        assert!(
            Instant::now() < deadline && matches!(f.flow, Flow::Entering | Flow::World),
            "{:?} {} {:?}",
            f.flow,
            f.status,
            f.world.distant.center
        );
        let center = f.world.distant.center;
        let generation = f.generation;
        let frame = host.update_terrain(|_, _| true).unwrap();
        assert_eq!((frame.near_error, frame.far_error), (None, None));
        assert!(frame.attempts <= 2);
        if frame.near_columns() == 49
            && frame.work.near_pending == 0
            && destination.is_none_or(|expected| center == expected)
        {
            let r = frame.coverage().unwrap();
            assert_eq!(r.near_current, 392);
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
    let base = std::env::var_os("EXA_HOST_TEST_DIR").map_or_else(
        || Path::new(env!("CARGO_MANIFEST_DIR")).join("../target/native-host"),
        PathBuf::from,
    );
    let stamp = SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .unwrap()
        .as_nanos();
    fs::create_dir_all(&base).unwrap();
    let dir = base.join(format!("terrain-{}-{stamp}", std::process::id()));
    fs::create_dir(&dir).unwrap();
    eprintln!("terrain test {dir:?}");
    let mut host = Host::default();
    assert!(host.set_identity_path(dir.join("client.uuid")));
    let enter = || Destination::Singleplayer {
        save: dir.join("world.bin"),
        name: "Terrain".into(),
        mode: GameMode::Sandbox,
    };
    host.enter(enter());
    let _ = wait_world(&mut host, None);
    host.dispatch(
        host.frame().scope,
        Command::Chat("/tp -200.5 110 300.5".into()),
    )
    .unwrap();
    let before = wait_world(&mut host, Some([-13, 18]));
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
    let after = wait_world(&mut host, None);
    assert!(before.is_disjoint(&after));
    host.request_exit();
    let end = Instant::now() + Duration::from_secs(30);
    while host.frame().flow != Flow::Exited {
        host.tick(0., None);
        assert!(Instant::now() < end && !host.frame().local_error);
        thread::sleep(Duration::from_millis(5));
    }
    assert!(dir.join("world.bin").is_file());
}
