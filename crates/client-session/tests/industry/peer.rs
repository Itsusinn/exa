//! QUIC connection lifetime, ordered player input and snapshot waits.
use super::{
    geometry::{aim, device_target},
    loopback, online,
};
use exa_client_session::network_client::{connect_endpoint, read_message, write_message};
use exa_client_state::voxel::Client3d;
use exa_protocol::{ClientMessage, Equipment, PlayerInput, PROTOCOL_VERSION};
use exa_server::voxel::VoxelWorld;
use std::{sync::Arc, time::Duration};
use tokio::sync::Mutex;

const DEFAULT_TIMEOUT: Duration = Duration::from_secs(10);

pub(super) async fn start_pair(
    world: VoxelWorld,
    identities: [u8; 2],
) -> (Arc<Mutex<VoxelWorld>>, loopback::Server, Peer, Peer) {
    start_pair_with_timeout(world, identities, DEFAULT_TIMEOUT).await
}

pub(super) async fn start_pair_with_timeout(
    world: VoxelWorld,
    [a, b]: [u8; 2],
    timeout: Duration,
) -> (Arc<Mutex<VoxelWorld>>, loopback::Server, Peer, Peer) {
    let manager = Arc::new(Mutex::new(world));
    let (address, cert, server) = loopback::Server::start(manager.clone());
    let first = Peer::connect(address, cert.clone(), a, timeout).await;
    let second = Peer::connect(address, cert, b, timeout).await;
    (manager, server, first, second)
}

pub(super) async fn reopen(world: VoxelWorld, identity: u8) -> (loopback::Server, Peer) {
    let (address, cert, server) = loopback::Server::start(Arc::new(Mutex::new(world)));
    let peer = Peer::connect(address, cert, identity, DEFAULT_TIMEOUT).await;
    (server, peer)
}

pub(super) struct Peer {
    _endpoint: quinn::Endpoint,
    connection: quinn::Connection,
    send: quinn::SendStream,
    pub(super) model: Arc<Mutex<Client3d>>,
    reader: tokio::task::JoinHandle<()>,
    sequence: u32,
    timeout: Duration,
}

impl Peer {
    async fn connect(
        address: std::net::SocketAddr,
        cert: Vec<u8>,
        identity: u8,
        timeout: Duration,
    ) -> Self {
        let (endpoint, connection) = connect_endpoint(address, cert).await.unwrap();
        let source = online::Connection::new();
        let (mut send, mut recv) = connection.open_bi().await.unwrap();
        write_message(
            &mut send,
            &ClientMessage::Login {
                version: PROTOCOL_VERSION,
                player_name: format!("Industrial {identity}"),
                player_uuid: [identity; 16],
            },
        )
        .await
        .unwrap();
        let model = Arc::new(Mutex::new(Client3d::default()));
        let received = model.clone();
        let reader = tokio::spawn(async move {
            while let Ok(message) = read_message(&mut recv).await {
                online::receive(&mut *received.lock().await, source, message);
            }
        });
        let peer = Self {
            _endpoint: endpoint,
            connection,
            send,
            model,
            reader,
            sequence: 0,
            timeout,
        };
        peer.wait(|m| m.ready).await;
        peer
    }

    pub(super) async fn wait(&self, predicate: impl Fn(&Client3d) -> bool) {
        self.wait_for("industrial condition", predicate).await;
    }

    pub(super) async fn wait_for(&self, condition: &str, predicate: impl Fn(&Client3d) -> bool) {
        let result = tokio::time::timeout(self.timeout, async {
            loop {
                if predicate(&*self.model.lock().await) {
                    return;
                }
                tokio::time::sleep(Duration::from_millis(10)).await;
            }
        })
        .await;
        if result.is_err() {
            let model = self.model.lock().await;
            panic!("{condition} timed out: player={}, tick={:?}, ack={}, body={:?}, equipment={:?}, inventory={:?}, error={}, log={:?}",
                model.player_id, model.online().and_then(|o| o.tick()), model.last_ack(),
                model.body.position, model.terrain.equipment, model.inventory, model.container_error, model.log);
        }
    }

    pub(super) async fn send(&mut self, message: ClientMessage) {
        write_message(&mut self.send, &message).await.unwrap();
    }

    pub(super) async fn chat(&mut self, text: &str) {
        self.send(ClientMessage::Chat3d { text: text.into() }).await;
    }

    pub(super) async fn teleport(&mut self, position: [f32; 3]) {
        tokio::time::sleep(Duration::from_millis(550)).await;
        self.chat(&format!(
            "/tp {} {} {}",
            position[0], position[1], position[2]
        ))
        .await;
        self.wait(|m| {
            exa_simulation::distance(m.body.position, position) < 0.01
                && m.terrain.nearby_known(position)
        })
        .await;
    }

    pub(super) async fn look_at(&mut self, point: [f32; 3]) -> (f32, f32) {
        let (yaw, pitch) = aim(self.model.lock().await.body.position, point);
        self.sequence += 1;
        self.send(ClientMessage::Input3d {
            generation: 0,
            seq: self.sequence,
            input: PlayerInput {
                yaw,
                pitch,
                ..Default::default()
            },
        })
        .await;
        (yaw, pitch)
    }

    pub(super) async fn point_at(&mut self, device: &Equipment) -> (f32, f32) {
        let (yaw, pitch) = self.look_at(device_target(device)).await;
        self.wait_for(
            &format!("aim input {} for device {}", self.sequence, device.id),
            |m| m.last_ack() == self.sequence,
        )
        .await;
        (yaw, pitch)
    }
}

impl Drop for Peer {
    fn drop(&mut self) {
        self.connection.close(0u32.into(), b"test complete");
        self.reader.abort();
    }
}
