//! Run the production TLS endpoint on a fresh loopback port and join it on shutdown.
use exa_server::{
    network::{make_server_endpoint, serve_endpoint},
    voxel::VoxelWorld,
};
use std::{net::SocketAddr, sync::Arc};
use tokio::{
    sync::{oneshot, Mutex},
    task::JoinHandle,
};

pub struct Server {
    stop: oneshot::Sender<()>,
    task: JoinHandle<anyhow::Result<()>>,
}
impl Server {
    pub fn start(world: Arc<Mutex<VoxelWorld>>) -> (SocketAddr, Vec<u8>, Self) {
        let (endpoint, cert) = make_server_endpoint("127.0.0.1:0".parse().unwrap()).unwrap();
        let address = endpoint.local_addr().unwrap();
        let (stop, stopped) = oneshot::channel();
        let task = tokio::spawn(serve_endpoint(endpoint, world, async {
            let _ = stopped.await;
        }));
        (address, cert, Self { stop, task })
    }
    pub async fn shutdown(self) {
        let notified = self.stop.send(());
        self.task
            .await
            .expect("loopback task panicked")
            .expect("loopback server failed");
        notified.expect("loopback server exited before shutdown");
    }
}
