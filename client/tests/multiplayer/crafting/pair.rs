//! Test data is installed only before the listener opens. After that the only
//! direct observations of the world are its clock and online count.
use super::*;
use exa_server::player_data::{self, PlayerData};
use std::{fs, path::PathBuf};
use uuid::Uuid;

pub(super) const LOG: &str = "exa:wood";
pub(super) const BOARD: &str = "exa:plank";
pub(super) const ROCK: &str = "exa:stone";
pub(super) const PLANKS: &str = "exa:plank_from_oak_log";
pub(super) const KNIFE: &str = "exa:craft/stone_knife";
pub(super) const MAKE_KNIFE: &str = "exa:craft_stone_knife";

pub(super) fn stack(id: &str, quantity: u32) -> InventoryEntry {
    InventoryEntry {
        item_id: id.into(),
        quantity,
        instance: None,
    }
}

pub(super) fn tool(id: &str, durability: u32) -> InventoryEntry {
    InventoryEntry {
        instance: Some(ItemInstance {
            uuid: Uuid::new_v4().into_bytes(),
            durability,
        }),
        ..stack(id, 1)
    }
}

pub(super) fn bag(items: impl IntoIterator<Item = InventoryEntry>) -> PlayerInventory {
    let mut bag = PlayerInventory::default();
    for (slot, item) in items.into_iter().enumerate() {
        bag.slots[slot] = Some(item);
    }
    bag
}

pub(super) fn start(recipe: &str, target_slot: Option<u8>) -> CraftAction {
    CraftAction::Start {
        recipe_id: recipe.into(),
        target_slot,
    }
}

pub(super) fn event(view: &CraftView, watermark: u64, request: u64, status: CraftStatus) {
    assert_eq!(view.request_id, watermark, "{view:?}");
    let result = view.result.as_ref().unwrap();
    assert_eq!(
        (result.request_id, result.status),
        (request, status),
        "{view:?}"
    );
}

pub(super) fn xp(view: &CraftView) -> [u8; 3] {
    [Skill::Carpentry, Skill::FirstAid, Skill::Mechanics].map(|s| view.progression.experience(s))
}

pub(super) struct Fixture {
    root: PathBuf,
    raw_uuid: [u8; 16],
    pub chest: Option<[i32; 3]>,
}

impl Fixture {
    pub fn new(name: &str, alice: &PlayerInventory, bob: &PlayerInventory) -> Self {
        let root = case_root(name);
        let path = root.join("world.bin");
        let mut world = VoxelWorld::open_or_create(&path, GameMode::Survival).unwrap();
        let chest = generated_chest(&world);
        let ids = [Uuid::new_v4().into_bytes(), Uuid::new_v4().into_bytes()];
        let (tx, _rx) = tokio::sync::mpsc::channel(64);
        world
            .register_profile(1, ids[0], "Alice".into(), tx.clone())
            .unwrap();
        world.register_profile(2, ids[1], "Bob".into(), tx).unwrap();
        world.save(&path).unwrap();
        let mut fixture = Self::prepare(root, ids, [alice, bob], |player, spawn| {
            if player.uuid != ids[1] {
                return;
            }
            // Pick an unoccupied second approach to the natural spawn chest.
            let [cx, cy, cz] = chest;
            let grid = &world.terrain;
            for y in cy - 1..=cy + 1 {
                for x in cx - 2..=cx + 2 {
                    for z in cz - 2..=cz + 2 {
                        let pos = [x as f32 + 0.5, y as f32, z as f32 + 0.5];
                        if grid.solid([x, y - 1, z])
                            && grid.get([x, y - 1, z]) != CHEST
                            && !exa_simulation::overlaps_grid(pos, grid)
                            && exa_simulation::container_reachable(grid, pos, chest)
                            && exa_simulation::distance(pos, spawn) > 1.0
                        {
                            player.pos = pos.map(f64::from);
                            return;
                        }
                    }
                }
            }
            panic!("missing second chest approach");
        });
        fixture.chest = Some(chest);
        fixture
    }

    pub fn cold() -> Self {
        let root = case_root("succession");
        // The rescue fixture's first profile enters at 2 HP just before
        // severe hypothermia. Put that profile on the raw stream for replay.
        rescue_fixture(&root.join("world.bin"));
        Self::prepare(
            root,
            [[2; 16], [1; 16]],
            [&bag([tool(CROWBAR, 35)]), &bag([stack(LOG, 1)])],
            |_, _| {},
        )
    }

    fn prepare(
        root: PathBuf,
        ids: [[u8; 16]; 2],
        inventories: [&PlayerInventory; 2],
        mut position: impl FnMut(&mut PlayerData, [f32; 3]),
    ) -> Self {
        let mut files = fs::read_dir(root.join("world.players")).unwrap();
        let file = files.next().unwrap().unwrap().path();
        assert!(files.next().is_none());
        let mut players = player_data::read(&file).unwrap();
        assert_eq!(players.players.len(), 2);
        let spawn = players
            .players
            .iter()
            .find(|p| p.uuid == ids[0])
            .unwrap()
            .pos
            .map(|p| p as f32);
        for player in &mut players.players {
            let i = ids.iter().position(|id| id == &player.uuid).unwrap();
            position(player, spawn);
            *player = PlayerData::capture(
                player.uuid,
                player.name.clone(),
                player.restore().unwrap().0,
                player.health as i32,
                player.rotation,
                inventories[i],
            )
            .unwrap();
        }
        let prepared = file.with_extension("fixture");
        player_data::write_new(&prepared, &players).unwrap();
        fs::rename(prepared, file).unwrap();
        fs::write(
            root.join("alice.uuid"),
            Uuid::from_bytes(ids[0]).to_string(),
        )
        .unwrap();
        Self {
            root,
            raw_uuid: ids[1],
            chest: None,
        }
    }

    pub async fn connect(&self) -> Pair {
        let world = Arc::new(Mutex::new(
            VoxelWorld::open_or_create(&self.root.join("world.bin"), GameMode::Survival).unwrap(),
        ));
        let (endpoint, cert) = make_server_endpoint("127.0.0.1:0".parse().unwrap()).unwrap();
        let address = endpoint.local_addr().unwrap();
        let (stop, stopped) = oneshot::channel();
        let server = tokio::spawn(serve_endpoint(endpoint, world.clone(), async {
            let _ = stopped.await;
        }));
        let alice = connect_session(&self.root, address, &cert).await;

        let (client, bob) = connect_endpoint(address, cert).await.unwrap();
        let (mut send, mut recv) = bob.open_bi().await.unwrap();
        let bob_id = login_uuid(&mut send, &mut recv, "Bob", self.raw_uuid).await;
        assert_ne!(bob_id, alice.model.player_id);
        verify_catalog(&mut recv, &alice).await;
        let state = barrier(&mut send, &mut recv, 1).await;
        let mut pair = Pair {
            alice,
            state,
            bob_id,
            send,
            recv,
            bob,
            client,
            world,
            stop,
            server,
        };
        pair.until("both grounded and mutually visible", |p| {
            p.alice.model.body.grounded
                && p.state.body.grounded
                && p.state
                    .actors
                    .iter()
                    .any(|a| a.id == p.alice.model.player_id)
                && p.alice.model.actors.iter().any(|a| a.id == p.bob_id)
        })
        .await;
        println!(
            "D3 {:?} {address} Alice={} Bob={}",
            self.root, pair.alice.model.player_id, bob_id
        );
        pair
    }
}

pub(super) struct Pair {
    pub alice: Session,
    pub state: Snapshot3d,
    pub bob_id: u32,
    send: quinn::SendStream,
    recv: quinn::RecvStream,
    bob: quinn::Connection,
    client: quinn::Endpoint,
    world: Arc<Mutex<VoxelWorld>>,
    stop: oneshot::Sender<()>,
    server: tokio::task::JoinHandle<anyhow::Result<()>>,
}

impl Pair {
    pub fn owner(&self) -> &CraftView {
        self.alice.craft_view().unwrap()
    }
    pub fn other(&self) -> &CraftView {
        self.state
            .survival
            .as_ref()
            .unwrap()
            .craft
            .as_ref()
            .unwrap()
    }

    // Always finish the current frame. The timeout is fatal, never followed
    // by another read. Pump Session even while waiting only for Bob, and vice versa.
    pub async fn until(&mut self, phase: &str, mut done: impl FnMut(&Self) -> bool) {
        let deadline = tokio::time::Instant::now() + Duration::from_secs(15);
        while !done(self) {
            let next = tokio::time::timeout_at(deadline, through_input(&mut self.recv, 0)).await;
            self.state = next.unwrap_or_else(|_| {
                panic!(
                    "{phase}: Alice connected={} request={:?} rev={} error={}, Bob hp={} seq={} request={:?} rev={} error={}",
                    self.alice.connected(),
                    self.alice.craft_view().map(|view| view.request_id),
                    self.alice.model.inventory.revision,
                    !self.alice.model.container_error.is_empty(),
                    self.state.hp,
                    self.state.seq,
                    self.state.survival.as_ref().and_then(|life| life.craft.as_ref()).map(|view| view.request_id),
                    self.state.inventory.revision,
                    !self.state.container_error.is_empty()
                )
            });
            self.alice.tick();
        }
    }

    pub async fn write(&mut self, message: ClientMessage) {
        write_message(&mut self.send, &message).await.unwrap();
    }

    pub async fn request(&mut self, id: u64, generation: u32, revision: u64, action: CraftAction) {
        self.write(ClientMessage::Craft(CraftRequest {
            player_id: self.bob_id,
            generation,
            request_id: id,
            revision,
            action,
        }))
        .await;
    }

    pub async fn command(&mut self, id: u64, action: CraftAction) {
        self.request(id, 1, self.state.inventory.revision, action)
            .await;
        self.until("raw craft acknowledgement", |p| p.other().request_id >= id)
            .await;
    }

    pub async fn input(&mut self, generation: u32, input: PlayerInput) {
        let seq = self.state.seq + 1;
        self.write(ClientMessage::Input3d {
            generation,
            seq,
            input,
        })
        .await;
        self.until("input barrier", |p| p.state.seq >= seq).await;
        assert_eq!(self.state.seq, seq);
    }

    pub async fn ticks(&self) -> u64 {
        self.world.lock().await.clock().elapsed_ticks()
    }

    pub async fn reconnect(&mut self) {
        let old_id = self.alice.model.player_id;
        self.alice.disconnect();
        self.until("Alice logged out", |p| {
            !p.alice.shutdown_pending() && !p.state.actors.iter().any(|a| a.id == old_id)
        })
        .await;
        assert_eq!(self.world.lock().await.player_count(), 1);
        assert!(self.alice.craft_view().is_none() && self.alice.recipe_table().is_err());
        self.alice.connect();
        self.until("Alice logged back in", |p| {
            p.alice.model.ready
                && p.state
                    .actors
                    .iter()
                    .any(|a| a.id == p.alice.model.player_id)
        })
        .await;
        assert_ne!(self.alice.model.player_id, old_id);
        assert_eq!(self.alice.recipe_table().unwrap().iter().len(), 38);
    }

    pub async fn shutdown(mut self) {
        assert_eq!(self.world.lock().await.player_count(), 2);
        self.alice.disconnect();
        self.write(ClientMessage::Logout).await;
        let mut poll = tokio::time::interval(Duration::from_millis(5));
        while self.world.lock().await.player_count() != 0 || self.alice.shutdown_pending() {
            poll.tick().await;
            self.alice.tick();
        }
        self.bob.closed().await;
        self.client.wait_idle().await;
        self.stop.send(()).unwrap();
        self.server.await.unwrap().unwrap();
        assert_eq!(self.world.lock().await.player_count(), 0);
        assert!(!self.alice.connected() && !self.alice.shutdown_pending());
    }
}
