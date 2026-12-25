//! A shared loopback authority for isolated two-controller tests.
use exa_client::local_server::{LocalEvent, LocalServer};
use exa_native_client::settings::Startup;
use std::{
    fs,
    io::Write,
    path::Path,
    thread,
    time::{Duration, Instant},
};

fn event(server: &mut LocalServer) -> LocalEvent {
    let end = Instant::now() + Duration::from_secs(45);
    loop {
        if let Some(e) = server.poll() {
            return e;
        }
        assert!(Instant::now() < end, "Server timeout");
        thread::sleep(Duration::from_millis(5));
    }
}

pub(crate) fn session<T>(
    dir: &Path,
    names: [&str; 2],
    restart: bool,
    run: impl FnOnce(&[Startup; 2]) -> T,
) -> T {
    let mut server =
        exa_local_server::start(dir.join("world.bin"), exa_protocol::GameMode::Sandbox).unwrap();
    let LocalEvent::Ready(address, bytes) = event(&mut server) else {
        panic!("Local startup failed")
    };
    assert!(address.ip().is_loopback());
    let cert = dir.join(if restart { "second.der" } else { "first.der" });
    fs::File::create_new(&cert)
        .unwrap()
        .write_all(&bytes)
        .unwrap();

    let starts = names.map(|name| {
        Startup::resolve(
            [
                "--connect",
                "--server",
                &address.to_string(),
                "--cert",
                cert.to_str().unwrap(),
                "--name",
                name,
            ],
            dir,
            Some(dir),
            |_| None,
        )
        .unwrap()
    });
    let result = std::panic::catch_unwind(std::panic::AssertUnwindSafe(|| run(&starts)));
    server.stop();
    let LocalEvent::Finished(done) = event(&mut server) else {
        panic!("Missing server shutdown")
    };
    done.unwrap();
    let _locks = [
        "world.bin.lock".to_owned(),
        format!("{}.uuid.lock", names[0]),
        format!("{}.uuid.lock", names[1]),
    ]
    .map(|name| {
        let lock = fs::File::open(dir.join(name)).unwrap();
        assert_eq!(lock.metadata().unwrap().len(), 0);
        lock.try_lock().unwrap();
        lock
    });
    std::net::UdpSocket::bind(address).unwrap();
    eprintln!("Shutdown restart={restart}: verified three locks and loopback port");
    result.unwrap_or_else(|error| std::panic::resume_unwind(error))
}
