//! Read a real ordered QUIC stream, then exercise cache and mesher handoff.
use crate::loopback;
use exa_client_session::distant::Mesher;
use exa_client_session::network_client::{connect_endpoint, read_message, write_message};
use exa_client_state::voxel::Client3d;
use exa_protocol::*;
use exa_server::voxel::VoxelWorld;
use std::{
    collections::BTreeSet,
    path::Path,
    sync::Arc,
    time::{Duration, Instant},
};
use tokio::sync::Mutex;

#[derive(Default)]
struct Received {
    model: Client3d,
    epoch: u64,
    center: [i32; 2],
    first_far_near_sections: Option<usize>,
    far_bytes_received: usize,
    acknowledged: u32,
}

impl Received {
    fn apply(&mut self, source: crate::online::Connection, message: ServerMessage) {
        let changed_tile = match &message {
            ServerMessage::DistantTile {
                epoch,
                key,
                revision,
                blocks,
            } => Some((*epoch, *key, *revision, blocks.clone())),
            _ => None,
        };
        match &message {
            ServerMessage::Welcome3d { .. } => {
                self.epoch = 0;
                self.center = [0; 2];
            }
            ServerMessage::DistantView { epoch, center } => {
                if *epoch > self.epoch {
                    self.epoch = *epoch;
                    self.center = *center;
                }
            }
            ServerMessage::DistantTile { blocks, .. } => {
                self.first_far_near_sections
                    .get_or_insert(self.model.terrain.blocks.len());
                self.far_bytes_received += blocks.len();
            }
            ServerMessage::World3d(frame) => self.acknowledged = frame.snapshot.seq,
            _ => {}
        }
        crate::online::receive(&mut self.model, source, message);
        assert_eq!(self.model.distant.epoch, self.epoch);
        let cache = &self.model.distant;
        assert!(cache.tiles.len() <= MAX_CACHED_TILES);
        assert!(cache.raw_bytes() <= MAX_DISTANT_CACHE_BYTES);
        assert!(cache.desired.len() <= MAX_WANTED_TILES);
        if let Some((epoch, key, revision, blocks)) = changed_tile {
            if epoch == self.epoch && cache.desired.contains(&key) {
                let actual = &cache.tiles[&key];
                assert!(actual.revision >= revision);
                if actual.revision == revision {
                    assert_eq!(
                        actual.blocks.as_ref(),
                        blocks.as_slice(),
                        "production cache preserves wire facts"
                    );
                }
            }
        }
        assert!(
            self.model.terrain.blocks.len() <= MAX_LOADED_SECTIONS,
            "render-only terrain must not inflate the collision Grid"
        );
    }

    fn guard(&self) -> Option<(u8, u64)> {
        let cache = &self.model.distant;
        if !cache.desired.contains(&GUARD) {
            return None;
        }
        Some((cache.fine_block(TARGET), cache.tiles.get(&GUARD)?.revision))
    }

    fn has_preview_outside(&self, explored: &BTreeSet<[i32; 2]>) -> bool {
        self.model.distant.tiles.keys().any(|key| {
            let [x, z] = key.origin.map(|v| v.div_euclid(16));
            let width = i32::from(key.stride);
            (z..z + width).any(|cz| (x..x + width).any(|cx| !explored.contains(&[cx, cz])))
        })
    }
}

struct Peer {
    _endpoint: quinn::Endpoint,
    connection: quinn::Connection,
    send: quinn::SendStream,
    state: Arc<Mutex<Received>>,
    reader: tokio::task::JoinHandle<()>,
}

impl Peer {
    async fn connect(address: std::net::SocketAddr, certificate: Vec<u8>, identity: u8) -> Self {
        let (endpoint, connection) = connect_endpoint(address, certificate).await.unwrap();
        let source = crate::online::Connection::new();
        let (mut send, mut recv) = connection.open_bi().await.unwrap();
        write_message(
            &mut send,
            &ClientMessage::Login {
                version: PROTOCOL_VERSION,
                player_name: format!("Distant {identity}"),
                player_uuid: [identity; 16],
            },
        )
        .await
        .unwrap();
        let state = Arc::new(Mutex::new(Received::default()));
        let received = state.clone();
        let reader = tokio::spawn(async move {
            while let Ok(message) = read_message(&mut recv).await {
                received.lock().await.apply(source, message);
            }
        });
        let peer = Self {
            _endpoint: endpoint,
            connection,
            send,
            state,
            reader,
        };
        peer.wait("login", |s| s.model.ready).await;
        peer
    }

    async fn wait(&self, label: &str, done: impl Fn(&Received) -> bool) {
        self.wait_for(label, Duration::from_secs(60), done).await;
    }

    async fn wait_for(&self, label: &str, duration: Duration, done: impl Fn(&Received) -> bool) {
        let deadline = Instant::now() + duration;
        loop {
            let s = self.state.lock().await;
            if done(&s) {
                return;
            }
            assert!(
                !self.reader.is_finished(),
                "reader failed while waiting for {label}"
            );
            assert!(
                Instant::now() < deadline,
                "{label}: pos={:?} near={} far={} epoch={} center={:?} edit_error={} log={:?}",
                s.model.body.position,
                s.model.terrain.blocks.len(),
                s.model.distant.tiles.len(),
                s.epoch,
                s.center,
                s.model.container_error,
                s.model.log
            );
            drop(s);
            tokio::time::sleep(Duration::from_millis(10)).await;
        }
    }

    async fn send(&mut self, message: ClientMessage) {
        write_message(&mut self.send, &message).await.unwrap();
    }

    async fn command(&mut self, text: String) {
        // Authority commands have a 15-tick cooldown, including rejected commands.
        tokio::time::sleep(Duration::from_millis(600)).await;
        self.send(ClientMessage::Chat3d { text }).await;
    }

    async fn teleport(&mut self, point: [f32; 3]) {
        self.command(format!("/tp {} {} {}", point[0], point[1], point[2]))
            .await;
        self.wait("teleport acknowledged", |s| {
            exa_simulation::distance(s.model.body.position, point) < 0.01
                && s.center == column_at(point)
        })
        .await;
    }

    async fn close(self) {
        self.connection.close(0u32.into(), b"distant test done");
        self.reader.await.unwrap();
    }
}

const TARGET: [i32; 3] = [8, 108, 8];
const ANCHOR: [i32; 3] = [8, 107, 8];
const HOME: [f32; 3] = [8.5, 110.0, 8.5];
// Four columns west keeps the landmark in the 1 m guard, outside collision.
const WATCH: [f32; 3] = [HOME[0] - 64.0, HOME[1], HOME[2]];
const GUARD: DistantTileKey = DistantTileKey {
    origin: [0, 0],
    stride: 1,
};

fn fixture_world() -> VoxelWorld {
    let mut world = VoxelWorld::new(12345).unwrap();
    // Finish the fixture before starting the server so all subsequent edits
    // pass through the production revision and cache invalidation paths.
    for y in (0..WORLD_HEIGHT).step_by(16) {
        let origin = [0, y, 0];
        if !world.terrain.blocks.contains_key(&origin) {
            assert!(world.terrain.apply_chunk(origin, &[AIR; 4096]));
        }
    }
    world.terrain.set(TARGET, PLANK);
    world.terrain.set(ANCHOR, STONE);
    world
}

async fn check_preview(
    observer: &mut Peer,
    world: &Mutex<VoxelWorld>,
    save: &Path,
) -> (usize, usize) {
    observer
        .wait("near world first", |s| {
            s.model.terrain.blocks.len() == MAX_LOADED_SECTIONS
        })
        .await;
    let before = world.lock().await.terrain.columns();
    observer
        .send(ClientMessage::Input3d {
            generation: 0,
            seq: 1,
            input: PlayerInput::default(),
        })
        .await;
    observer
        .wait_for(
            "input acknowledgement during distant streaming",
            Duration::from_secs(3),
            |s| s.acknowledged >= 1,
        )
        .await;
    observer
        .wait("preview outside explored columns", |s| {
            s.has_preview_outside(&before)
        })
        .await;
    let initial_bytes = {
        let s = observer.state.lock().await;
        assert!(
            s.first_far_near_sections.unwrap() > 0,
            "near chunks must precede far geometry"
        );
        s.far_bytes_received
    };
    {
        let world = world.lock().await;
        assert_eq!(
            world.terrain.columns(),
            before,
            "preview must leave exploration unchanged"
        );
        world.save(save).unwrap();
    }
    assert_eq!(
        VoxelWorld::load(save).unwrap().terrain.columns(),
        before,
        "saving after previews must not persist unknown far columns"
    );
    (before.len(), initial_bytes)
}

impl Peer {
    async fn fly_home(&mut self) {
        self.command("/fly on".into()).await;
        self.wait("flight", |s| s.model.flying).await;
        self.teleport(HOME).await;
    }

    async fn wait_for_guard(&self, block: u8, after: Option<u64>) -> u64 {
        self.wait("current guard outside collision", |s| {
            s.guard().is_some_and(|(value, revision)| {
                value == block && after.is_none_or(|old| revision > old)
            }) && s.model.terrain.get(TARGET) == 255
        })
        .await;
        self.state.lock().await.guard().unwrap().1
    }

    async fn edit(&mut self, world: &Mutex<VoxelWorld>, place: bool) {
        // A legal ray must hit the landmark first, then its support.
        let pitch = -1.5;
        let hit =
            exa_simulation::targeting::target_block(&world.lock().await.terrain, HOME, 0.0, pitch)
                .unwrap();
        let (target, expected) = if place {
            (ANCHOR, STONE)
        } else {
            (TARGET, PLANK)
        };
        assert_eq!(hit.position, target);
        if place {
            assert_eq!(hit.normal, [0, 1, 0]);
        }
        let inventory_revision = self.state.lock().await.model.inventory.revision;
        self.send(ClientMessage::EditBlock(
            0,
            BlockEdit {
                target,
                expected,
                yaw: 0.0,
                pitch,
                place,
                slot: 0,
                inventory_revision,
            },
        ))
        .await;
        self.wait("edit reaches near Grid", |s| {
            s.model.terrain.get(TARGET) == if place { PLANK } else { AIR }
        })
        .await;
    }

    async fn ready_guard(&self, mesher: &mut Mesher, revision: u64) {
        mesher.set_fallback_columns(std::iter::once(GUARD.origin));
        let deadline = Instant::now() + Duration::from_secs(10);
        loop {
            let mut s = self.state.lock().await;
            if let Some(key) = mesher.peek_key(&mut s.model, 1) {
                assert_eq!(
                    (key.tile, key.revision, key.epoch),
                    (GUARD, revision, s.epoch)
                );
                return;
            }
            assert_eq!(mesher.error(), None);
            assert!(
                Instant::now() < deadline,
                "guard mesh missing for revision {revision}"
            );
            drop(s);
            tokio::time::sleep(Duration::from_millis(5)).await;
        }
    }
}

async fn check_remote_edits(world: &Mutex<VoxelWorld>, observer: &Peer, editor: &mut Peer) {
    editor
        .wait("fixture landmark in near Grid", |s| {
            s.model.terrain.get(TARGET) == PLANK
        })
        .await;
    let original = observer.wait_for_guard(PLANK, None).await;
    // Leave a completed result waiting for upload while another peer mines.
    let mut mesher = Mesher::default();
    observer.ready_guard(&mut mesher, original).await;
    editor.edit(world, false).await;
    let mined = observer.wait_for_guard(AIR, Some(original)).await;
    {
        let mut s = observer.state.lock().await;
        assert!(mesher.take(&mut s.model, 1).is_none());
        assert_eq!(mesher.discarded, 1);
        assert!(s.model.distant.dirty.contains(&GUARD));
    }
    observer.ready_guard(&mut mesher, mined).await;
    {
        let mut s = observer.state.lock().await;
        let ready = mesher.take(&mut s.model, 1).unwrap();
        assert_eq!(ready.key.revision, mined);
        assert!(!s.model.distant.dirty.contains(&GUARD));
    }
    tokio::time::sleep(Duration::from_millis(250)).await;
    editor.edit(world, true).await;
    observer.wait_for_guard(PLANK, Some(mined)).await;
    assert_eq!(world.lock().await.terrain.get(TARGET), PLANK);
}

async fn check_round_trip(observer: &mut Peer) {
    let epoch_before = observer.state.lock().await.epoch;
    observer.teleport([-256.5, 110.0, -256.5]).await;
    {
        let s = observer.state.lock().await;
        assert!(!s.model.distant.desired.contains(&GUARD));
        assert_eq!(s.model.distant.fine_block(TARGET), 255);
    }
    observer.teleport(WATCH).await;
    observer.wait_for_guard(PLANK, None).await;
    observer
        .wait("near columns restored", |s| {
            s.model.terrain.blocks.len() == MAX_LOADED_SECTIONS
        })
        .await;
    let s = observer.state.lock().await;
    assert!(s.epoch >= epoch_before + 2);
    assert_eq!(s.model.distant.center, column_at(WATCH));
}

pub(super) async fn run() {
    let root = Path::new(env!("CARGO_MANIFEST_DIR"))
        .join("../../target/distant-quic")
        .join(uuid::Uuid::new_v4().to_string());
    std::fs::create_dir_all(&root).unwrap();
    let save = root.join("world3d.bin");
    let world = Arc::new(Mutex::new(fixture_world()));
    let (address, cert, server) = loopback::Server::start(world.clone());
    let mut observer = Peer::connect(address, cert.clone(), 171).await;
    observer.fly_home().await;
    let (explored, initial_bytes) = check_preview(&mut observer, &world, &save).await;
    observer.teleport(WATCH).await;
    observer.wait_for_guard(PLANK, None).await;

    let mut editor = Peer::connect(address, cert.clone(), 172).await;
    editor.fly_home().await;
    check_remote_edits(&world, &observer, &mut editor).await;
    check_round_trip(&mut observer).await;
    observer.close().await;

    let observer = Peer::connect(address, cert, 171).await;
    observer.wait_for_guard(PLANK, None).await;
    world.lock().await.save(&save).unwrap();
    assert_eq!(VoxelWorld::load(&save).unwrap().terrain.get(TARGET), PLANK);
    let reconnect_bytes = observer.state.lock().await.far_bytes_received;
    observer.close().await;
    editor.close().await;
    server.shutdown().await;

    let metrics = format!(
        r#"{{
            "passed":true,
            "coverage_scope":"bounded guard facts; full 2km coverage belongs to GPU cold review",
            "near_section_limit":{MAX_LOADED_SECTIONS},
            "far_cache_limit":{MAX_CACHED_TILES},
            "initial_far_bytes_received":{initial_bytes},
            "reconnect_far_bytes_received":{reconnect_bytes},
            "preview_saved_columns_before":{explored},
            "target":{TARGET:?}
        }}"#
    );
    std::fs::write(root.join("metrics.json"), metrics).unwrap();
    println!("DISTANT_QUIC_EVIDENCE={}", root.display());
}
