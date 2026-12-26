//! Local TLS setup for two controllers using a shared, isolated world.
use exa_client_session::local_server::{LocalEvent, LocalServer};
use std::{
    fs::File,
    io::{self, Write},
    net::{SocketAddr, UdpSocket},
    path::Path,
    thread,
    time::{Duration, Instant},
};

fn event(server: &mut LocalServer) -> io::Result<LocalEvent> {
    let deadline = Instant::now() + Duration::from_secs(45);
    loop {
        if let Some(e) = server.poll() {
            return Ok(e);
        }
        if Instant::now() >= deadline {
            return Err(io::Error::new(
                io::ErrorKind::TimedOut,
                "Local authority timeout",
            ));
        }
        thread::sleep(Duration::from_millis(5));
    }
}
pub struct Authority {
    server: LocalServer,
    pub address: SocketAddr,
}
impl Authority {
    pub fn start(dir: &Path, certificate: &Path) -> io::Result<Self> {
        let mut server =
            exa_local_server::start(dir.join("world.bin"), exa_protocol::GameMode::Sandbox)
                .map_err(io::Error::other)?;
        let (address, bytes) = match event(&mut server)? {
            LocalEvent::Ready(address, bytes) => (address, bytes),
            LocalEvent::Finished(result) => {
                result.map_err(io::Error::other)?;
                return Err(io::Error::other("Server exited before startup"));
            }
        };
        assert!(address.ip().is_loopback());
        File::create_new(certificate)?.write_all(&bytes)?;
        Ok(Self { server, address })
    }
    pub fn stop(mut self) -> io::Result<()> {
        self.server.stop();
        let LocalEvent::Finished(result) = event(&mut self.server)? else {
            return Err(io::Error::other("Duplicate readiness event"));
        };
        result.map_err(io::Error::other)?;
        UdpSocket::bind(self.address)?;
        Ok(())
    }
}

pub fn released(dir: &Path, identities: [&str; 2]) -> io::Result<()> {
    let mut locks = Vec::new();
    for name in ["world.bin", identities[0], identities[1]] {
        let f = File::open(dir.join(format!("{name}.lock")))?;
        assert_eq!(f.metadata()?.len(), 0);
        f.try_lock().map_err(io::Error::other)?;
        locks.push(f);
    }
    Ok(())
}
