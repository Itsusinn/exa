//! An owned loopback authority. All disk/network work stays off the host thread.
use anyhow::{Context, Result};
use exa_protocol::GameMode;
use exa_server::{network, voxel::VoxelWorld};
use std::{net::SocketAddr, path::PathBuf};
use tokio::sync::{mpsc, oneshot};

pub enum LocalEvent {
    Ready(SocketAddr, Vec<u8>),
    Finished(Result<()>),
}

pub struct LocalServer {
    events: mpsc::Receiver<LocalEvent>,
    shutdown: Option<oneshot::Sender<()>>,
    pub stopping: bool,
}

impl LocalServer {
    pub fn start(path: PathBuf) -> Result<Self> {
        Self::start_with_mode(path, GameMode::Sandbox)
    }

    pub fn start_with_mode(path: PathBuf, mode: GameMode) -> Result<Self> {
        let (tx, events) = mpsc::channel(2);
        let (shutdown, rx) = oneshot::channel();
        std::thread::Builder::new()
            .name("exa-local-server".into())
            .spawn(move || {
                let result = (|| {
                    let runtime = tokio::runtime::Builder::new_current_thread()
                        .enable_all()
                        .build()?;
                    runtime.block_on(run(path, mode, &tx, rx))
                })();
                let _ = tx.blocking_send(LocalEvent::Finished(result));
            })?;
        Ok(Self {
            events,
            shutdown: Some(shutdown),
            stopping: false,
        })
    }

    pub fn stop(&mut self) {
        self.stopping = true;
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

async fn run(
    path: PathBuf,
    mode: GameMode,
    tx: &mpsc::Sender<LocalEvent>,
    shutdown: oneshot::Receiver<()>,
) -> Result<()> {
    if let Some(parent) = path.parent().filter(|p| !p.as_os_str().is_empty()) {
        std::fs::create_dir_all(parent)?;
    }
    // Held until save completes; a second local client must not overwrite this world.
    let _lock = exa_server::voxel::lock_world(&path)?;
    let mut world = VoxelWorld::open_or_create(&path, mode)?;
    let (endpoint, certificate) = network::make_server_endpoint("127.0.0.1:0".parse()?)?;
    tx.send(LocalEvent::Ready(endpoint.local_addr()?, certificate))
        .await
        .context("local session closed")?;
    network::serve_world(endpoint, &mut world, async {
        let _ = shutdown.await;
    })
    .await?;
    world.save(&path).context("save single-player world")?;
    Ok(())
}
