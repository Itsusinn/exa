use exa_client::{
    local_server::{LocalEvent, LocalServer},
    session::{FrontierEvents, VehicleClick},
};
use exa_native_client::{Command, CommandError, Destination, Flow, Frame, Host};
use exa_protocol::{vehicle::VehicleAction, GameMode, PlayerInput};
use exa_simulation::DT;
use std::{
    fs,
    path::{Path, PathBuf},
    thread,
    time::{Duration, Instant, SystemTime, UNIX_EPOCH},
};

fn isolated(name: &str) -> (Host, PathBuf) {
    let root = std::env::var_os("EXA_HOST_TEST_DIR").map_or_else(
        || Path::new(env!("CARGO_MANIFEST_DIR")).join("../../target/native-host"),
        PathBuf::from,
    );
    let stamp = SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .unwrap()
        .as_nanos();
    let dir = root.join(format!("{name}-{}-{stamp}", std::process::id()));
    fs::create_dir_all(&root).unwrap();
    fs::create_dir(&dir).unwrap();
    eprintln!("host test {dir:?}");
    let mut host = Host::with_launcher(exa_local_server::start);
    assert!(host.set_identity_path(dir.join("client.uuid")));
    (host, dir)
}

fn local(dir: &Path, name: &str, mode: GameMode) -> Destination {
    Destination::Singleplayer {
        save: dir.join("world.bin"),
        name: name.into(),
        mode,
    }
}

fn wait(host: &mut Host, done: impl Fn(&Frame<'_>) -> bool) {
    let deadline = Instant::now() + Duration::from_secs(30);
    loop {
        // Suppress input sampled during loading on the first ready frame.
        let entering = host.frame().flow == Flow::Entering;
        let controls = entering.then(|| (host.frame().scope, actions()));
        host.tick(if entering { DT } else { 0. }, controls);
        let f = host.frame();
        if entering && f.world.ready {
            assert_eq!(f.rotation, f.world.spawn_rotation);
            assert_eq!(f.render_position, f.world.body.position);
            assert!(f.world.pending.is_empty());
        }
        if done(&f) {
            return;
        }
        assert!(
            Instant::now() < deadline && !matches!(f.flow, Flow::Home | Flow::Exited),
            "Session wait failed: {f:?}"
        );
        thread::sleep(Duration::from_millis(5));
    }
}

fn idle(f: &Frame<'_>) -> bool {
    !f.local_running && !f.shutdown_pending && !f.connected && !f.world.ready
}

fn actions() -> PlayerInput {
    PlayerInput {
        attack: true,
        pickup: true,
        ..Default::default()
    }
}

#[test]
fn local_login_edges_focus_and_teleport_use_production_prediction() {
    let (mut host, dir) = isolated("movement");
    host.enter(local(&dir, "Walker", GameMode::Sandbox));
    assert!(!host.set_identity_path(dir.join("other.uuid")));
    wait(&mut host, |f| f.world.ready);
    let f = host.frame();
    assert!(f.local_running && f.connected && !f.demo);
    let scope = f.scope;
    host.tick(0., Some((scope, actions())));
    host.release_controls();
    host.tick(DT, Some((scope, actions())));
    let f = host.frame();
    let (_, first) = f.world.pending.back().unwrap();
    assert!(!first.attack && !first.pickup);
    let scope = f.scope;
    host.tick(0., Some((scope, actions())));
    let walk = PlayerInput {
        forward: 1.,
        ..Default::default()
    };
    host.tick(DT * 2.25, Some((scope, walk)));
    let f = host.frame();
    let mut steps = f.world.pending.iter().rev();
    let (last, second) = *steps.next().unwrap();
    let (_, first) = *steps.next().unwrap();
    assert_eq!(second, walk);
    assert!(first.attack && first.pickup);
    assert_ne!(f.world.body.position, f.world.authoritative_body().position);
    wait(&mut host, |f| f.world.last_ack() >= last);
    host.dispatch(scope, Command::Chat("/tp -200.5 110 300.5".into()))
        .unwrap();
    wait(&mut host, |f| {
        f.world.authoritative_body().position[0] < -200.
    });
    assert_eq!(
        host.frame().render_position,
        host.frame().world.body.position
    );
    host.request_exit();
    assert_eq!(host.frame().flow, Flow::Stopping);
    wait(&mut host, |f| f.flow == Flow::Exited && idle(f));
    assert!(dir.join("world.bin").is_file());
}

#[test]
fn survival_replies_persist_until_read_and_reopen_keeps_identity_and_world() {
    let (mut host, dir) = isolated("reopen");
    host.enter(local(&dir, "First", GameMode::Survival));
    wait(&mut host, |f| f.world.ready);
    let f = host.frame();
    let id = fs::read(dir.join("client.uuid")).unwrap();
    let tool = f.world.inventory.slots[0].clone().unwrap();
    assert!(tool.instance.is_some());
    let source = f.frontier_source.unwrap();
    let scope = f.scope;
    let state = f.world.online().unwrap();
    let turn = state.dialogue().unwrap().first_page();
    let view = state.private().unwrap();
    let click = VehicleClick {
        player_id: view.player_id,
        generation: view.generation,
        rotation: f.rotation,
        action: VehicleAction::Inspect { id: 1 },
    };
    host.dispatch(scope, Command::Page(source, turn)).unwrap();
    host.dispatch(scope, Command::Vehicle(source, click))
        .unwrap();
    wait(&mut host, |f| {
        let state = f.world.online().unwrap();
        state.dialogue().unwrap().pending_page().is_none()
            && state.transfer().unwrap().pending().is_none()
    });
    let tick = host.frame().world.online().unwrap().tick();
    wait(&mut host, |f| f.world.online().unwrap().tick() > tick);
    assert_eq!(
        host.dispatch(scope, Command::Page(source, turn)),
        Err(CommandError::UnreadReply)
    );
    let events = host.take_frontier_events();
    assert_eq!(events.page.unwrap().player_id, click.player_id);
    assert_eq!(events.vehicle.unwrap().0.action, click.action);
    assert_eq!(host.take_frontier_events(), FrontierEvents::default());
    let (_, clock) = host.frame().world.calendar.unwrap();
    host.disconnect();
    wait(&mut host, |f| f.flow == Flow::Home && idle(f));
    assert!(!host.frame().local_error);
    host.enter(local(&dir, "Renamed", GameMode::Sandbox));
    wait(&mut host, |f| f.world.ready);
    let f = host.frame();
    assert_eq!(fs::read(dir.join("client.uuid")).unwrap(), id);
    assert_eq!(f.world.inventory.slots[0].as_ref(), Some(&tool));
    let (mode, later) = f.world.calendar.unwrap();
    assert_eq!(mode, GameMode::Survival);
    assert!(later >= clock);
    assert_ne!(f.frontier_source, Some(source));
    assert_eq!(
        host.dispatch(scope, Command::Page(source, turn)),
        Err(CommandError::Stale)
    );
    host.enter(Destination::Demo);
    assert_eq!(host.frame().flow, Flow::Stopping);
    wait(&mut host, |f| {
        f.demo && !f.shutdown_pending && !f.local_running
    });
    assert_eq!(host.take_frontier_events(), FrontierEvents::default());
    host.disconnect();
}

#[test]
fn cancel_loading_and_failed_save_never_auto_exit_or_replace_map() {
    let (mut host, dir) = isolated("cancel");
    host.enter(local(&dir, "Cancel", GameMode::Sandbox));
    host.disconnect();
    wait(&mut host, |f| {
        assert!(!f.connected && !f.world.ready);
        f.flow == Flow::Home && idle(f)
    });
    let path = dir.join("world.bin");
    let original = fs::read(&path).unwrap();
    host.enter(local(&dir, "Retry", GameMode::Sandbox));
    wait(&mut host, |f| f.world.ready);
    fs::create_dir(path.with_extension("tmp")).unwrap();
    host.request_exit();
    host.request_exit();
    wait(&mut host, |f| f.flow == Flow::Home && idle(f));
    assert!(host.frame().local_error);
    assert!(host.frame().status.contains("save single-player world"));
    assert_eq!(fs::read(path).unwrap(), original);
    host.request_exit();
    assert_eq!(host.frame().flow, Flow::Exited);
}

fn server_event(server: &mut LocalServer) -> LocalEvent {
    let deadline = Instant::now() + Duration::from_secs(30);
    loop {
        if let Some(event) = server.poll() {
            return event;
        }
        assert!(Instant::now() < deadline);
        thread::sleep(Duration::from_millis(5));
    }
}

#[test]
fn remote_rejects_other_server_certificate_then_accepts_this_server() {
    let (mut host, dir) = isolated("tls");
    let mut server =
        exa_local_server::start(dir.join("other.bin"), exa_protocol::GameMode::Sandbox).unwrap();
    let LocalEvent::Ready(_, wrong) = server_event(&mut server) else {
        panic!("other failed")
    };
    server.stop();
    assert!(matches!(
        server_event(&mut server),
        LocalEvent::Finished(Ok(()))
    ));
    let mut server =
        exa_local_server::start(dir.join("world.bin"), exa_protocol::GameMode::Sandbox).unwrap();
    let LocalEvent::Ready(address, correct) = server_event(&mut server) else {
        panic!("server failed")
    };
    let cert = dir.join("server.der");
    let remote = || Destination::Multiplayer {
        address: address.to_string(),
        name: "Remote".into(),
        certificate: cert.to_str().unwrap().into(),
    };
    let key = dir.join("client.uuid");
    let mut previous = Vec::new();
    let mut identity = None;
    for (bytes, expected) in [
        (None, "read server certificate"),
        (Some(&b"not a certificate"[..]), "load server certificate"),
        (Some(wrong.as_slice()), "certificate"),
    ] {
        if let Some(data) = bytes {
            fs::write(&cert, data).unwrap();
        }
        host.enter(remote());
        previous.push(host.frame().scope);
        wait(&mut host, |f| {
            assert!(!f.world.ready && f.frontier_source.is_none() && f.world.pending.is_empty());
            f.flow == Flow::Home && idle(f)
        });
        let reason = host.frame().status.to_lowercase();
        assert!(
            reason.contains(expected) || (expected == "certificate" && reason.contains("issuer")),
            "Missing expected TLS failure"
        );
        assert!(!host.frame().local_error);
        let id = fs::read(&key).unwrap();
        assert!(!id.is_empty() && *identity.get_or_insert_with(|| id.clone()) == id);
        assert!(fs::read(&cert).ok().as_deref() == bytes);
    }
    fs::write(&cert, &correct).unwrap();
    host.enter(remote());
    wait(&mut host, |f| {
        f.world.ready && f.connected && !f.local_running
    });
    for scope in previous {
        assert_eq!(
            host.dispatch(scope, Command::NewCharacter),
            Err(CommandError::Stale)
        );
    }
    assert!(fs::read(&key).unwrap() == identity.unwrap());
    assert!(fs::read(&cert).unwrap() == correct);
    host.request_exit();
    wait(&mut host, |f| f.flow == Flow::Exited && idle(f));
    server.stop();
    assert!(matches!(
        server_event(&mut server),
        LocalEvent::Finished(Ok(()))
    ));
    released(&dir);
}

fn checkpoint_files(dir: &Path) -> std::collections::BTreeMap<PathBuf, (SystemTime, Vec<u8>)> {
    let mut files = std::collections::BTreeMap::new();
    for entry in fs::read_dir(dir).unwrap() {
        let path = entry.unwrap().path();
        let meta = fs::symlink_metadata(&path).unwrap();
        if meta.is_dir() {
            files.extend(checkpoint_files(&path));
        } else {
            assert!(meta.is_file());
            files.insert(
                path.clone(),
                (meta.modified().unwrap(), fs::read(&path).unwrap()),
            );
        }
    }
    files
}

fn released(dir: &Path) {
    let _locks = ["world.bin.lock", "client.uuid.lock"].map(|name| {
        let file = fs::File::options()
            .write(true)
            .open(dir.join(name))
            .unwrap();
        assert_eq!(file.metadata().unwrap().len(), 0);
        file.try_lock().unwrap();
        file
    });
}

#[test]
fn damaged_checkpoint_returns_home_preserves_files_and_allows_clean_retry() {
    let (mut host, dir) = isolated("damaged");
    host.enter(local(&dir, "Survivor", GameMode::Survival));
    wait(&mut host, |f| f.world.ready);
    let initial = host.frame();
    let scope = initial.scope;
    let source = initial.frontier_source.unwrap();
    let starter = initial.world.inventory.slots[0].clone().unwrap();
    let identity = fs::read(dir.join("client.uuid")).unwrap();
    host.disconnect();
    wait(&mut host, |f| f.flow == Flow::Home && idle(f));
    assert!(!host.frame().local_error);
    released(&dir);

    let manifest = dir.join("world.bin");
    let clean = fs::read(&manifest).unwrap();
    assert!(clean.starts_with(b"DNG3D001"));
    let mut entries = fs::read_dir(dir.join("world.industry")).unwrap();
    let industry = entries.next().unwrap().unwrap().path();
    assert!(entries.next().is_none());
    let archive = fs::read(&industry).unwrap();
    assert!(archive.starts_with(b"DNGIND08"));
    let mut corrupted = archive.clone();
    corrupted[0] ^= 1;
    let mut trailing = clean.clone();
    trailing.push(0);
    for (path, damaged, reason) in [
        (&manifest, &b"legacy flat world"[..], "not a 3D save"),
        (&manifest, &clean[..8], "decode 3D world"),
        (&manifest, &trailing, "trailing world manifest data"),
        (&industry, &corrupted, "invalid archive magic"),
    ] {
        fs::write(path, damaged).unwrap();
        let before = checkpoint_files(&dir);
        host.enter(local(&dir, "Survivor", GameMode::Sandbox));
        wait(&mut host, |f| {
            assert!(!f.world.ready && !f.connected && f.frontier_source.is_none());
            f.flow == Flow::Home && idle(f)
        });
        assert!(
            host.frame().local_error && host.frame().status.contains(reason),
            "Unexpected checkpoint error for {reason}"
        );
        assert_eq!(
            host.dispatch(scope, Command::NewCharacter),
            Err(CommandError::Stale)
        );
        assert!(
            before == checkpoint_files(&dir),
            "Rejected checkpoint changed"
        );
        released(&dir);
        fs::write(path, if path == &manifest { &clean } else { &archive }).unwrap();
    }

    host.enter(local(&dir, "Survivor", GameMode::Sandbox));
    wait(&mut host, |f| f.world.ready);
    let f = host.frame();
    assert!(!f.local_error && f.connected);
    assert_eq!(f.world.calendar.unwrap().0, GameMode::Survival);
    assert_ne!(f.frontier_source.unwrap(), source);
    assert_eq!(f.world.inventory.slots[0].as_ref(), Some(&starter));
    assert!(fs::read(dir.join("client.uuid")).unwrap() == identity);
    host.request_exit();
    wait(&mut host, |f| f.flow == Flow::Exited && idle(f));
    assert!(!host.frame().local_error);
    released(&dir);
}

#[path = "host_quic/impaired.rs"]
mod impaired;
