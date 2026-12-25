//! Nonblocking control surface for a loopback authority supplied by the host.
use anyhow::Result;
use exa_protocol::GameMode;
use std::{net::SocketAddr, path::PathBuf};
use tokio::sync::{mpsc, oneshot};

pub type Launcher = fn(PathBuf, GameMode) -> Result<LocalServer>;

#[derive(Debug)]
pub struct NoSpawnLand;

impl std::fmt::Display for NoSpawnLand {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.write_str("no safe spawn land")
    }
}

pub enum LocalEvent {
    Ready(SocketAddr, Vec<u8>),
    Finished(Result<()>),
}

pub struct LocalServer {
    events: mpsc::Receiver<LocalEvent>,
    shutdown: Option<oneshot::Sender<()>>,
}

impl LocalServer {
    pub fn new(events: mpsc::Receiver<LocalEvent>, shutdown: oneshot::Sender<()>) -> Self {
        Self {
            events,
            shutdown: Some(shutdown),
        }
    }

    pub fn stop(&mut self) {
        if let Some(tx) = self.shutdown.take() {
            let _ = tx.send(());
        }
    }

    pub fn poll(&mut self) -> Option<LocalEvent> {
        match self.events.try_recv() {
            Ok(event) => Some(event),
            Err(mpsc::error::TryRecvError::Empty) => None,
            Err(mpsc::error::TryRecvError::Disconnected) => Some(LocalEvent::Finished(Err(
                anyhow::anyhow!("local server worker stopped unexpectedly"),
            ))),
        }
    }
}

impl Drop for LocalServer {
    fn drop(&mut self) {
        self.stop();
    }
}
