//! An owned loopback authority. All disk/network work stays off the host thread.
use anyhow::{Context, Result};
use exa_client_session::local_server::{LocalEvent, LocalServer, NoSpawnLand};
use exa_protocol::GameMode;
use exa_server::{network, voxel::VoxelWorld};
use std::path::PathBuf;
use tokio::sync::{mpsc, oneshot};

pub fn start(path: PathBuf, mode: GameMode) -> Result<LocalServer> {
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
            let _ = tx.blocking_send(LocalEvent::Finished(result.map_err(classify)));
        })?;
    Ok(LocalServer::new(events, shutdown))
}

fn classify(error: anyhow::Error) -> anyhow::Error {
    if error.is::<exa_server::voxel::InsufficientSpawnLand>() {
        error.context(NoSpawnLand)
    } else {
        error
    }
}

#[test]
fn spawn_failure_keeps_its_cause_and_type() {
    let error = classify(
        anyhow::Error::new(exa_server::voxel::InsufficientSpawnLand)
            .context("Cannot generate terrain"),
    );
    assert!(error.is::<NoSpawnLand>());
    assert!(error.is::<exa_server::voxel::InsufficientSpawnLand>());
    assert!(format!("{error:#}").is_ascii() && format!("{error:?}").is_ascii());
    assert!(!classify(anyhow::anyhow!("missing checkpoint")).is::<NoSpawnLand>());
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
